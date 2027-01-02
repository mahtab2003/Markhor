// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-calendar — Calendar for Markhor (v0.0.17 F2-A).
//!
//! Store: ~/.local/share/markhor/calendar.json (shared with the
//! Calendar widget; v0.0.17 extends it compatibly — old events
//! without the new fields load with defaults):
//!   {"calendars":[{"id","name","colour","visible"}],
//!    "events":[{"id","title","date","start","end","notes",
//!               "location","calendar","recur","recur_until",
//!               "reminder_min","notified_for","all_day","end_date"}]}
//! v0.0.22: `all_day` (bool, absent = false/timed) and `end_date`
//! (inclusive last day of an all-day span, absent/null = single
//! day / timed). Year view joins Day/Week/Month (Cmd/Ctrl+4).
//! recur is none|daily|weekly|monthly|yearly (monthly clamps to
//! the month's last day, yearly Feb 29 -> Feb 28); reminder_min
//! is minutes before the occurrence (-1 = none) and fires a real
//! desktop notification through markhor-notify exactly once per
//! occurrence (`notified_for` persists the occurrence key).
//! iCalendar import/export is an RFC 5545 subset incl. RRULE,
//! LOCATION and VALARM TRIGGER; GUI uses ~/markhor-calendar.ics.
//!
//! Headless hooks (proof scripts): `--import <path>`,
//! `--export <path>`, `--list` (one CALENDAR_EVENT line per event
//! incl. all_day/end_date), `--check` (fire due reminders once),
//! `--occurrences <title-substr> <from YYYY-MM-DD> <count>`
//! prints the next occurrence dates of the matching event.

// Shared per-app scaffolding (copied common.rs): this
// app does not use every helper the other apps do.
#[allow(dead_code)]
mod common;

use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;

use common::{
    draw_dialog, draw_field, shortcut_letter, swatch_hex, swatch_rgba, Dialog, Field, SWATCHES,
};
use markhor_appkit::{decode_key, fmt_date, fmt_time, parse_date, parse_time, Date, Hits, Key};
use markhor_theme::LiveTheme;

#[derive(Clone, Debug, PartialEq)]
struct CalEvent {
    id: String,
    title: String,
    date: Date,
    start: (u32, u32),
    end: (u32, u32),
    notes: String,
    location: String,
    calendar: String,
    recur: String,
    recur_until: Option<Date>,
    /// RRULE INTERVAL (every N days/weeks/months/years);
    /// 1 for editor-made events, preserved across edits.
    recur_interval: u32,
    reminder_min: i64,
    notified_for: String,
    /// All-day event: start/end times are ignored for display
    /// and ICS; the event spans date..=end_date (inclusive).
    all_day: bool,
    end_date: Option<Date>,
    /// Phase 4 invitees (§6.2): names or email addresses,
    /// ICS ATTENDEE on import/export. Absent in old stores.
    invitees: Vec<String>,
    /// R130: ICS EXDATE occurrence dates (deleted single
    /// occurrences of a recurring event). Absent in old
    /// stores; preserved across editor edits.
    exdates: Vec<Date>,
}

/// Parse the editor's comma-separated invitees field.
/// R182: editor date/time field width with its Pick…
/// button (76 + gap) reserved INSIDE the card. Date
/// fields took the full field width, so the button
/// painted ~62 px past the sheet's right edge (clipped,
/// half-clickable). Pure.
fn pick_field_width(fw: i32, spacing_sm: i32) -> i32 {
    (fw - 76 - spacing_sm.max(0)).max(90).min(fw.max(90))
}

fn parse_invitees(text: &str) -> Vec<String> {
    text.split(',')
        .map(|x| x.trim().to_string())
        .filter(|x| !x.is_empty())
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
struct CalList {
    id: String,
    name: String,
    colour: String,
    visible: bool,
}

fn default_calendars() -> Vec<CalList> {
    vec![
        CalList {
            id: "home".into(),
            name: "Home".into(),
            colour: "blue".into(),
            visible: true,
        },
        CalList {
            id: "work".into(),
            name: "Work".into(),
            colour: "orange".into(),
            visible: true,
        },
    ]
}

fn store_path() -> std::path::PathBuf {
    markhor_core::data_dir().join("calendar.json")
}

fn load_store() -> (Vec<CalList>, Vec<CalEvent>) {
    let v = markhor_appkit::load_json(&store_path());
    let mut calendars = Vec::new();
    if let Some(arr) = v.get("calendars").and_then(|e| e.as_array()) {
        for c in arr {
            let g = |k: &str| c.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
            if !g("id").is_empty() {
                calendars.push(CalList {
                    id: g("id"),
                    name: if g("name").is_empty() {
                        g("id")
                    } else {
                        g("name")
                    },
                    colour: if g("colour").is_empty() {
                        "blue".into()
                    } else {
                        g("colour")
                    },
                    visible: c.get("visible").and_then(|x| x.as_bool()).unwrap_or(true),
                });
            }
        }
    }
    if calendars.is_empty() {
        calendars = default_calendars();
    }
    let mut events = Vec::new();
    if let Some(arr) = v.get("events").and_then(|e| e.as_array()) {
        for e in arr {
            let (Some(date), Some(start), Some(end)) = (
                e.get("date").and_then(|d| d.as_str()).and_then(parse_date),
                e.get("start").and_then(|d| d.as_str()).and_then(parse_time),
                e.get("end").and_then(|d| d.as_str()).and_then(parse_time),
            ) else {
                continue;
            };
            let g = |k: &str| e.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
            events.push(CalEvent {
                id: g("id"),
                title: g("title"),
                date,
                start,
                end,
                notes: g("notes"),
                location: g("location"),
                calendar: if g("calendar").is_empty() {
                    calendars[0].id.clone()
                } else {
                    g("calendar")
                },
                recur: match g("recur").as_str() {
                    r @ ("daily" | "weekly" | "monthly" | "yearly") => r.to_string(),
                    _ => "none".into(),
                },
                recur_interval: e
                    .get("recur_interval")
                    .and_then(|x| x.as_u64())
                    .map(|n| n.clamp(1, 999) as u32)
                    .unwrap_or(1),
                recur_until: e
                    .get("recur_until")
                    .and_then(|d| d.as_str())
                    .and_then(parse_date),
                reminder_min: e
                    .get("reminder_min")
                    .and_then(|x| x.as_i64())
                    .map(|n| if n < 0 { -1 } else { n.min(31 * 1440) })
                    .unwrap_or(-1),
                notified_for: g("notified_for"),
                all_day: e.get("all_day").and_then(|x| x.as_bool()).unwrap_or(false),
                end_date: e
                    .get("end_date")
                    .and_then(|d| d.as_str())
                    .and_then(parse_date),
                invitees: e
                    .get("invitees")
                    .and_then(|x| x.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default(),
                exdates: e
                    .get("exdates")
                    .and_then(|x| x.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_str().and_then(parse_date)).collect())
                    .unwrap_or_default(),
            });
        }
    }
    events.sort_by_key(|e| (e.date, e.start));
    (calendars, events)
}

fn save_store(calendars: &[CalList], events: &[CalEvent]) {
    let cals: Vec<serde_json::Value> = calendars
        .iter()
        .map(|c| serde_json::json!({"id": c.id, "name": c.name, "colour": c.colour, "visible": c.visible}))
        .collect();
    let evs: Vec<serde_json::Value> = events
        .iter()
        .map(|e| {
            serde_json::json!({
                "id": e.id, "title": e.title, "date": fmt_date(&e.date),
                "start": fmt_time(e.start.0, e.start.1), "end": fmt_time(e.end.0, e.end.1),
                "notes": e.notes, "location": e.location, "calendar": e.calendar,
                "recur": e.recur,
                "recur_until": e.recur_until.map(|d| fmt_date(&d)),
                "recur_interval": e.recur_interval,
                "reminder_min": e.reminder_min, "notified_for": e.notified_for,
                "all_day": e.all_day,
                "end_date": e.end_date.map(|d| fmt_date(&d)),
                "invitees": e.invitees,
                "exdates": e.exdates.iter().map(|d| fmt_date(d)).collect::<Vec<_>>(),
            })
        })
        .collect();
    markhor_appkit::save_json(
        &store_path(),
        &serde_json::json!({ "calendars": cals, "events": evs }),
    );
}

// --- recurrence --------------------------------------------------------------

fn add_days(d: Date, n: i64) -> Date {
    markhor_appkit::civil_from_days(markhor_appkit::days_from_civil(d.y, d.m, d.d) + n)
}

/// Inclusive span length in days beyond the first (0 = single
/// day / timed). Only all-day events span.
fn span_days(e: &CalEvent) -> i64 {
    if !e.all_day {
        return 0;
    }
    match e.end_date {
        Some(end) if end > e.date => {
            markhor_appkit::days_from_civil(end.y, end.m, end.d)
                - markhor_appkit::days_from_civil(e.date.y, e.date.m, e.date.d)
        }
        _ => 0,
    }
}

/// Does an occurrence of the event START on `date`?
fn occurs_start_on(e: &CalEvent, date: Date) -> bool {
    if e.exdates.contains(&date) {
        return false;
    }
    if date < e.date {
        return false;
    }
    if let Some(until) = e.recur_until {
        if date > until {
            return false;
        }
    }
    let interval = e.recur_interval.max(1) as i64;
    let diff = markhor_appkit::days_from_civil(date.y, date.m, date.d)
        - markhor_appkit::days_from_civil(e.date.y, e.date.m, e.date.d);
    match e.recur.as_str() {
        "daily" => diff % interval == 0,
        "weekly" => diff % (7 * interval) == 0,
        "monthly" => {
            let months = (date.y as i64 - e.date.y as i64) * 12
                + (date.m as i64 - e.date.m as i64);
            months % interval == 0
                && date.d == e.date.d.min(markhor_appkit::days_in_month(date.y, date.m))
        }
        "yearly" => {
            (date.y as i64 - e.date.y as i64) % interval == 0
                && date.m == e.date.m
                && date.d == e.date.d.min(markhor_appkit::days_in_month(date.y, date.m))
        }
        _ => date == e.date,
    }
}

/// Does the event occur on `date` (any day of an all-day span)?
fn occurs_on(e: &CalEvent, date: Date) -> bool {
    (0..=span_days(e)).any(|off| occurs_start_on(e, add_days(date, -off)))
}

/// Next occurrence date on/after `from` (bounded search).
fn next_occurrence(e: &CalEvent, from: Date) -> Option<Date> {
    let start = if from > e.date { from } else { e.date };
    for i in 0..(366 * 5) {
        let d = add_days(start, i);
        if let Some(until) = e.recur_until {
            if d > until {
                return None;
            }
        }
        if occurs_start_on(e, d) {
            return Some(d);
        }
        if !matches!(e.recur.as_str(), "daily" | "weekly" | "monthly" | "yearly") {
            return None;
        }
    }
    None
}

/// Fire reminders whose fire-time has passed for an occurrence
/// that has not started yet (or started within the last hour, so
/// a sleeping machine still tells you). Once per occurrence.
fn fire_reminders(calendars: &[CalList], events: &mut Vec<CalEvent>) -> usize {
    let now = markhor_appkit::now_local();
    let now_min = markhor_appkit::to_epoch_min(&now);
    let mut fired = 0;
    for e in events.iter_mut() {
        if e.reminder_min < 0 {
            continue;
        }
        // Occurrences that could be in the reminder window:
        // as far ahead as the reminder itself reaches (an
        // imported 1-week alarm fired 2 days early before,
        // because the window stopped at +2 days). Only the
        // occurrence START day counts: a multi-day all-day
        // event re-fired on every day of its span.
        let window = (e.reminder_min / 1440 + 2).clamp(3, 33);
        for off in 0..window {
            let d = add_days(now.date, off);
            if !occurs_start_on(e, d) {
                continue;
            }
            let occ_min = markhor_appkit::days_from_civil(d.y, d.m, d.d) * 1440
                + (e.start.0 * 60 + e.start.1) as i64;
            let fire_min = occ_min - e.reminder_min;
            let key = format!("{}T{}", fmt_date(&d), fmt_time(e.start.0, e.start.1));
            if fire_min <= now_min && now_min <= occ_min + 60 && e.notified_for != key {
                let body = if e.all_day {
                    if e.location.is_empty() {
                        format!("{} · All-day", markhor_appkit::relative_day_label(&d, &now.date))
                    } else {
                        format!("{} · All-day · {}", markhor_appkit::relative_day_label(&d, &now.date), e.location)
                    }
                } else if e.location.is_empty() {
                    format!(
                        "{} {}–{}",
                        markhor_appkit::relative_day_label(&d, &now.date),
                        fmt_time(e.start.0, e.start.1),
                        fmt_time(e.end.0, e.end.1)
                    )
                } else {
                    format!(
                        "{} {} · {}",
                        markhor_appkit::relative_day_label(&d, &now.date),
                        fmt_time(e.start.0, e.start.1),
                        e.location
                    )
                };
                if markhor_appkit::notify("markhor-calendar", &e.title, &body, "office-calendar") {
                    e.notified_for = key;
                    fired += 1;
                }
            }
        }
    }
    if fired > 0 {
        save_store(calendars, events);
    }
    fired
}

// --- iCalendar subset --------------------------------------------------------

fn ics_escape(s: &str) -> String {
    // CR first-class too: a stored title containing \r\n
    // otherwise injects whole extra properties into the file.
    s.replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace("\r\n", "\\n")
        .replace('\n', "\\n")
        .replace('\r', "\\n")
}

fn ics_unescape(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') | Some('N') => out.push('\n'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn export_ics(calendars: &[CalList], events: &[CalEvent]) -> String {
    let mut s =
        String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Markhor//markhor-calendar//EN\r\n");
    for e in events {
        s.push_str("BEGIN:VEVENT\r\n");
        s.push_str(&format!("UID:{}@markhor\r\n", ics_escape(&e.id)));
        if e.all_day {
            // RFC 5545: DATE values, DTEND exclusive (day after
            // the inclusive end_date).
            let excl = add_days(e.end_date.unwrap_or(e.date), 1);
            s.push_str(&format!(
                "DTSTART;VALUE=DATE:{:04}{:02}{:02}\r\n",
                e.date.y, e.date.m, e.date.d
            ));
            s.push_str(&format!(
                "DTEND;VALUE=DATE:{:04}{:02}{:02}\r\n",
                excl.y, excl.m, excl.d
            ));
        } else {
            s.push_str(&format!(
                "DTSTART:{:04}{:02}{:02}T{:02}{:02}00\r\n",
                e.date.y, e.date.m, e.date.d, e.start.0, e.start.1
            ));
            s.push_str(&format!(
                "DTEND:{:04}{:02}{:02}T{:02}{:02}00\r\n",
                e.date.y, e.date.m, e.date.d, e.end.0, e.end.1
            ));
        }
        s.push_str(&format!("SUMMARY:{}\r\n", ics_escape(&e.title)));
        if !e.location.is_empty() {
            s.push_str(&format!("LOCATION:{}\r\n", ics_escape(&e.location)));
        }
        if !e.notes.is_empty() {
            s.push_str(&format!("DESCRIPTION:{}\r\n", ics_escape(&e.notes)));
        }
        for inv in &e.invitees {
            if inv.contains('@') {
                let addr: String = inv
                    .trim()
                    .chars()
                    .filter(|c| !c.is_whitespace() && *c != ';' && *c != ',')
                    .collect();
                s.push_str(&format!("ATTENDEE:mailto:{}\r\n", addr));
            } else {
                s.push_str(&format!("ATTENDEE;CN={}:mailto:unknown\r\n", ics_escape(inv)));
            }
        }
        if e.recur != "none" {
            let freq = e.recur.to_uppercase();
            let interval = if e.recur_interval > 1 {
                format!(";INTERVAL={}", e.recur_interval)
            } else {
                String::new()
            };
            match e.recur_until {
                Some(u) if e.all_day => s.push_str(&format!(
                    "RRULE:FREQ={}{};UNTIL={:04}{:02}{:02}\r\n",
                    freq, interval, u.y, u.m, u.d
                )),
                Some(u) => s.push_str(&format!(
                    "RRULE:FREQ={}{};UNTIL={:04}{:02}{:02}T235959\r\n",
                    freq, interval, u.y, u.m, u.d
                )),
                None => s.push_str(&format!("RRULE:FREQ={}{}\r\n", freq, interval)),
            }
        }
        for d in &e.exdates {
            if e.all_day {
                s.push_str(&format!("EXDATE;VALUE=DATE:{:04}{:02}{:02}\r\n", d.y, d.m, d.d));
            } else {
                s.push_str(&format!("EXDATE:{:04}{:02}{:02}T{:02}{:02}00\r\n", d.y, d.m, d.d, e.start.0, e.start.1));
            }
        }
        if let Some(cal) = calendars.iter().find(|c| c.id == e.calendar) {
            s.push_str(&format!("X-MARKHOR-CALENDAR:{}\r\n", ics_escape(&cal.name)));
        }
        if e.reminder_min >= 0 {
            s.push_str("BEGIN:VALARM\r\nACTION:DISPLAY\r\n");
            if e.reminder_min == 0 {
                s.push_str("TRIGGER:PT0M\r\n");
            } else if e.reminder_min % 1440 == 0 {
                s.push_str(&format!("TRIGGER:-P{}D\r\n", e.reminder_min / 1440));
            } else if e.reminder_min % 60 == 0 {
                s.push_str(&format!("TRIGGER:-PT{}H\r\n", e.reminder_min / 60));
            } else {
                s.push_str(&format!("TRIGGER:-PT{}M\r\n", e.reminder_min));
            }
            s.push_str("END:VALARM\r\n");
        }
        s.push_str("END:VEVENT\r\n");
    }
    s.push_str("END:VCALENDAR\r\n");
    s
}

fn parse_ics_dt(v: &str) -> Option<(Date, (u32, u32))> {
    let v = v.trim();
    if v.len() >= 8 {
        let y: i32 = v.get(0..4)?.parse().ok()?;
        let mo: u32 = v.get(4..6)?.parse().ok()?;
        let d: u32 = v.get(6..8)?.parse().ok()?;
        let (h, mi): (u32, u32) = if v.len() >= 13 && v.as_bytes().get(8) == Some(&b'T') {
            (v.get(9..11)?.parse().ok()?, v.get(11..13)?.parse().ok()?)
        } else {
            (9, 0)
        };
        // Reject impossible fields (20261340T2560 from a
        // corrupt/hostile file became a real stored event).
        if !(1..=12).contains(&mo)
            || d < 1
            || d > markhor_appkit::days_in_month(y, mo)
            || h > 23
            || mi > 59
        {
            return None;
        }
        return Some((Date { y, m: mo, d }, (h, mi)));
    }
    None
}

fn parse_trigger(v: &str) -> Option<i64> {
    // RFC 5545 duration: [+-]P[nW][nD][T[nH][nM][nS]] —
    // composite forms (-P1DT2H, -PT1H30M) included; every
    // multiply/add checked so a hostile -P99999999999999999D cannot
    // overflow. Negative (before start) -> positive minutes,
    // positive (after) -> negative, zero -> 0.
    let v = v.trim();
    let (neg, body) = match v.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, v.strip_prefix('+').unwrap_or(v)),
    };
    let body = body.strip_prefix('P')?;
    let (date_part, time_part) = match body.split_once('T') {
        Some((d, t)) => (d, Some(t)),
        None => (body, None),
    };
    let mut total_min: i64 = 0;
    let mut any = false;
    let mut scan = |part: &str, units: &[(char, i64)]| -> Option<()> {
        let mut num = String::new();
        for c in part.chars() {
            if c.is_ascii_digit() {
                num.push(c);
            } else {
                let mult = units.iter().find(|(u, _)| *u == c)?.1;
                let n: i64 = num.parse().ok()?;
                total_min = total_min.checked_add(n.checked_mul(mult)?)?;
                num.clear();
                any = true;
            }
        }
        if num.is_empty() { Some(()) } else { None }
    };
    scan(date_part, &[('W', 10080), ('D', 1440)])?;
    if let Some(t) = time_part {
        // Seconds round up to a minute (a -PT30S alarm is
        // still "before", not at-time).
        let (t, secs) = match t.strip_suffix('S') {
            Some(head) => {
                let cut = head.rfind(|c: char| !c.is_ascii_digit());
                match cut {
                    Some(i) => (&head[..=i], head[i + 1..].parse::<i64>().ok()?),
                    None => ("", head.parse::<i64>().ok()?),
                }
            }
            None => (t, 0),
        };
        scan(t, &[('H', 60), ('M', 1)])?;
        if secs > 0 {
            total_min = total_min.checked_add((secs + 59) / 60)?;
            any = true;
        }
    }
    if !any {
        return None;
    }
    Some(if neg || total_min == 0 {
        total_min
    } else {
        -total_min
    })
}

/// An ICS DTSTART/DTEND is an all-day DATE when it carries
/// VALUE=DATE or is a bare 8-digit YYYYMMDD value.
fn ics_is_date(params: &str, value: &str) -> bool {
    let v = value.trim();
    params
        .split(';')
        .any(|p| p.eq_ignore_ascii_case("VALUE=DATE"))
        || (v.len() == 8 && v.bytes().all(|b| b.is_ascii_digit()))
}

fn import_ics(text: &str, calendars: &mut Vec<CalList>) -> Vec<CalEvent> {
    let mut unfolded = String::new();
    for line in text.lines() {
        if (line.starts_with(' ') || line.starts_with('\t')) && !unfolded.is_empty() {
            unfolded.push_str(line.trim_start());
        } else {
            if !unfolded.is_empty() {
                unfolded.push('\n');
            }
            unfolded.push_str(line.trim_end());
        }
    }
    let mut out = Vec::new();
    let mut cur: Option<CalEvent> = None;
    // Exclusive all-day DTEND, applied at END:VEVENT so property
    // order in the file does not matter.
    let mut pending_end_excl: Option<Date> = None;
    let mut pending_count: Option<u32> = None;
    let mut n = 0;
    for line in unfolded.lines() {
        let (name, params, value) = match line.split_once(':') {
            Some((nm, v)) => {
                let mut parts = nm.splitn(2, ';');
                (parts.next().unwrap_or(nm), parts.next().unwrap_or(""), v)
            }
            None => continue,
        };
        let name_up = name.to_ascii_uppercase();
        match name_up.as_str() {
            "BEGIN" if value.eq_ignore_ascii_case("VEVENT") => {
                n += 1;
                pending_end_excl = None;
                pending_count = None;
                cur = Some(CalEvent {
                    id: format!("ics-{}-{}", markhor_appkit::now_unix(), n),
                    title: markhor_appkit::untitled_label("event", ""), // R297
                    date: markhor_appkit::now_local().date,
                    start: (9, 0),
                    end: (10, 0),
                    notes: String::new(),
                    location: String::new(),
                    calendar: calendars
                        .first()
                        .map(|c| c.id.clone())
                        .unwrap_or_else(|| "home".into()),
                    recur: "none".into(),
                    recur_until: None,
                    recur_interval: 1,
                    reminder_min: -1,
                    notified_for: String::new(),
                    all_day: false,
                    end_date: None,
                    invitees: Vec::new(),
                    exdates: Vec::new(),
                });
            }
            "UID" => {
                if let Some(c) = &mut cur {
                    c.id = value.trim().trim_end_matches("@markhor").to_string();
                }
            }
            "SUMMARY" => {
                if let Some(c) = &mut cur {
                    c.title = ics_unescape(value.trim());
                }
            }
            "DESCRIPTION" => {
                if let Some(c) = &mut cur {
                    c.notes = ics_unescape(value.trim());
                }
            }
            "LOCATION" => {
                if let Some(c) = &mut cur {
                    c.location = ics_unescape(value.trim());
                }
            }
            "ATTENDEE" => {
                if let Some(c) = &mut cur {
                    let cn = params
                        .split(';')
                        .find_map(|kv| kv.strip_prefix("CN="))
                        .map(|v| ics_unescape(v.trim_matches('"')));
                    let addr = value
                        .trim()
                        .strip_prefix("mailto:")
                        .unwrap_or(value.trim())
                        .to_string();
                    let who = match cn {
                        Some(name) if addr == "unknown" || addr.is_empty() => name,
                        _ => addr,
                    };
                    if !who.is_empty() && !c.invitees.contains(&who) {
                        c.invitees.push(who);
                    }
                }
            }
            "DTSTART" => {
                if let Some(c) = &mut cur {
                    if let Some((d, t)) = parse_ics_dt(value) {
                        c.date = d;
                        if ics_is_date(params, value) {
                            c.all_day = true;
                            c.start = (0, 0);
                            c.end = (0, 0);
                        } else {
                            c.start = t;
                        }
                    }
                }
            }
            "DTEND" => {
                if ics_is_date(params, value) {
                    if let Some((d, _)) = parse_ics_dt(value) {
                        pending_end_excl = Some(d);
                        if let Some(c) = &mut cur {
                            c.all_day = true;
                        }
                    }
                } else if let Some(c) = &mut cur {
                    if let Some((_, t)) = parse_ics_dt(value) {
                        c.end = t;
                    }
                }
            }
            "RRULE" => {
                if let Some(c) = &mut cur {
                    for part in value.split(';') {
                        let part = part.trim();
                        if let Some(freq) = part
                            .get(..5)
                            .filter(|k| k.eq_ignore_ascii_case("FREQ="))
                            .map(|_| &part[5..])
                        {
                            // Unsupported frequencies (HOURLY,
                            // MINUTELY...) must not import as a
                            // stored recur that never occurs.
                            c.recur = match freq.to_ascii_lowercase().as_str() {
                                r @ ("daily" | "weekly" | "monthly" | "yearly") => {
                                    r.to_string()
                                }
                                _ => "none".into(),
                            };
                        } else if let Some(iv) = part
                            .get(..9)
                            .filter(|k| k.eq_ignore_ascii_case("INTERVAL="))
                            .map(|_| &part[9..])
                        {
                            if let Ok(n) = iv.trim().parse::<u32>() {
                                c.recur_interval = n.clamp(1, 999);
                            }
                        } else if let Some(cnt) = part
                            .get(..6)
                            .filter(|k| k.eq_ignore_ascii_case("COUNT="))
                            .map(|_| &part[6..])
                        {
                            pending_count = cnt.trim().parse::<u32>().ok();
                        } else if let Some(until) = part
                            .get(..6)
                            .filter(|k| k.eq_ignore_ascii_case("UNTIL="))
                            .map(|_| &part[6..])
                        {
                            c.recur_until = parse_ics_dt(until).map(|(d, _)| d);
                        }
                    }
                }
            }
            "EXDATE" => {
                // R130: one or comma-separated dates; a
                // deleted occurrence must stay deleted.
                if let Some(c) = &mut cur {
                    for v in value.split(',') {
                        if let Some((d, _)) = parse_ics_dt(v.trim()) {
                            if !c.exdates.contains(&d) {
                                c.exdates.push(d);
                            }
                        }
                    }
                }
            }
            "TRIGGER" => {
                if let Some(c) = &mut cur {
                    if let Some(mins) = parse_trigger(value) {
                        c.reminder_min = if mins < 0 { -1 } else { mins.min(31 * 1440) };
                    }
                }
            }
            "X-MARKHOR-CALENDAR" => {
                let name = ics_unescape(value.trim());
                let id = common::slug(&name);
                if !calendars.iter().any(|c| c.id == id) {
                    let colour = SWATCHES[calendars.len() % SWATCHES.len()].0.to_string();
                    calendars.push(CalList {
                        id: id.clone(),
                        name,
                        colour,
                        visible: true,
                    });
                }
                if let Some(c) = &mut cur {
                    c.calendar = id;
                }
            }
            "END" if value.eq_ignore_ascii_case("VEVENT") => {
                if let Some(mut c) = cur.take() {
                    // COUNT=n becomes an UNTIL at the nth
                    // occurrence (the model has no count);
                    // ignoring it made the event repeat
                    // forever.
                    if let Some(count) = pending_count.take() {
                        if c.recur != "none" && c.recur_until.is_none() && count >= 1 {
                            let mut d = c.date;
                            let mut seen = 0u32;
                            for i in 0..(366 * 30) {
                                let cand = add_days(c.date, i);
                                if occurs_start_on(&c, cand) {
                                    seen += 1;
                                    d = cand;
                                    if seen >= count {
                                        break;
                                    }
                                }
                            }
                            c.recur_until = Some(d);
                        }
                    }
                    if c.all_day {
                        // DTEND is exclusive: inclusive end is the
                        // day before; absent/invalid = single day.
                        c.end_date = Some(match pending_end_excl.take() {
                            Some(excl) if excl > c.date => add_days(excl, -1),
                            _ => c.date,
                        });
                    }
                    out.push(c);
                }
            }
            _ => {}
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq)]
enum View {
    Day,
    Week,
    Month,
    Year,
}

impl View {
    fn name(self) -> &'static str {
        match self {
            View::Day => "day",
            View::Week => "week",
            View::Month => "month",
            View::Year => "year",
        }
    }
}

const RECURS: [&str; 5] = ["none", "daily", "weekly", "monthly", "yearly"];
const REMINDERS: [(i64, &str); 7] = [
    (-1, "None"),
    (0, "At time of event"),
    (5, "5 minutes before"),
    (15, "15 minutes before"),
    (30, "30 minutes before"),
    (60, "1 hour before"),
    (1440, "1 day before"),
];

struct Editor {
    id: Option<String>,
    title: Field,
    date: Field,
    start: Field,
    end: Field,
    location: Field,
    notes: Field,
    until: Field,
    calendar: String,
    recur: String,
    recur_interval: u32,
    exdates: Vec<Date>,
    reminder_min: i64,
    all_day: bool,
    end_date: Field,
    invitees: Field,
    // 0 title 1 date 2 start 3 end 4 location 5 notes 6 until
    // 7 end_date (all-day only; 2/3 hidden while all_day)
    // 8 invitees
    focus: usize,
}

impl Editor {
    fn field(&self, i: usize) -> &Field {
        match i {
            0 => &self.title,
            1 => &self.date,
            2 => &self.start,
            3 => &self.end,
            4 => &self.location,
            5 => &self.notes,
            6 => &self.until,
            8 => &self.invitees,
            _ => &self.end_date,
        }
    }
    fn field_mut(&mut self, i: usize) -> &mut Field {
        match i {
            0 => &mut self.title,
            1 => &mut self.date,
            2 => &mut self.start,
            3 => &mut self.end,
            4 => &mut self.location,
            5 => &mut self.notes,
            6 => &mut self.until,
            8 => &mut self.invitees,
            _ => &mut self.end_date,
        }
    }
}

/// v0.0.104 Day-view scroll. Audit: draw_day painted
/// all-day chips then timed cards until y passed the
/// pane bottom and broke, with no scrollbar or wheel
/// handling in markhor-calendar at all, so events past the
/// viewport on a busy day were unreachable there
/// (month/week "+N more" chips are summaries; Day is
/// the full list behind them). Now the whole day
/// (all-day header + chips, then timed cards) scrolls
/// in pixel units inside the same pane, clipped to it:
/// thumb painted per scrollbar_visibility in the right
/// gutter margin (cards keep their width), shared
/// appkit scrollbar math, one geometry helper for
/// paint + hit-test, press-on-thumb drag (grab offset
/// preserved), track click pages/jumps per
/// scrollbar_click checked before the other hits,
/// wheel over the pane scrolls the pane only, clamped
/// at both ends, reset on day/view change. Layout is
/// identical when everything fits (no thumb).
const DAY_CARD_H: i32 = 56;
const DAY_PITCH: i32 = 66;
const DAY_CHIP_H: i32 = 26; // v0.0.214 small text + 2*spacing_sm

fn day_content_h(all_day: usize, timed: usize, allday_h: i32, spacing_sm: i32) -> i32 {
    // Mirrors draw_day's layout exactly: 6px top inset,
    // optional "All-day" header + chips, then cards.
    let mut y = 6;
    if all_day > 0 {
        y += allday_h + all_day as i32 * (DAY_CHIP_H + spacing_sm);
        if timed == 0 {
            return y - spacing_sm;
        }
        y += spacing_sm;
    }
    if timed > 0 {
        y + (timed as i32 - 1) * DAY_PITCH + DAY_CARD_H
    } else {
        y
    }
}

fn day_max(all_day: usize, timed: usize, allday_h: i32, spacing_sm: i32, pane_h: i32) -> i32 {
    if pane_h <= 0 {
        return 0;
    }
    (day_content_h(all_day, timed, allday_h, spacing_sm) - pane_h).max(0)
}

struct PaneScrollbar {
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    max_off: i32,
    page: i32,
}

fn day_scrollbar(px: i32, pw: i32, gy: i32, ph: i32, max_off: i32, off: i32) -> Option<PaneScrollbar> {
    if max_off <= 0 || ph <= 0 {
        return None;
    }
    // Cards are px..px+pw; the thumb is 6 px in the
    // right gutter margin, same width as the other lists.
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        gy, ph, ph, max_off, off.clamp(0, max_off));
    Some(PaneScrollbar {
        track_x: px + pw + 5, track_y: gy, track_h: ph,
        thumb_y, thumb_h, max_off, page: ph,
    })
}

/// v0.0.105 search-results scroll. Audit: the results
/// list painted rows until ry passed h - 70 and broke,
/// with no scrollbar or wheel handling for the list,
/// so matches past the viewport were unreachable there
/// (rows are clickable and open the editor; Enter
/// opens the first result only). Now every match
/// scrolls in pixel units inside the same list area
/// under the fixed result-count header, clipped to
/// it, exactly like the Day pane: gutter thumb per
/// scrollbar_visibility (rows keep their width),
/// shared appkit math, one geometry helper for paint
/// + hit-test, thumb drag, track click per
/// scrollbar_click before the other hits, wheel over
/// the list only, clamped at both ends, reset when
/// the query/results change or search closes (never
/// opens mid-scroll). Layout is identical when
/// everything fits (no thumb).
fn search_row_h(m: &markhor_theme::Metrics) -> i32 { m.two_line_row_height - m.spacing_xs }
fn search_pitch(m: &markhor_theme::Metrics) -> i32 { m.two_line_row_height }

fn search_content_h(results: usize, m: &markhor_theme::Metrics) -> i32 {
    if results == 0 {
        0
    } else {
        (results as i32 - 1) * search_pitch(&m) + search_row_h(&m)
    }
}

fn search_max(results: usize, list_h: i32, m: &markhor_theme::Metrics) -> i32 {
    if list_h <= 0 {
        return 0;
    }
    (search_content_h(results, &m) - list_h).max(0)
}

fn search_scrollbar(px: i32, pw: i32, list_y: i32, list_h: i32, max_off: i32, off: i32) -> Option<PaneScrollbar> {
    if max_off <= 0 || list_h <= 0 {
        return None;
    }
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        list_y, list_h, list_h, max_off, off.clamp(0, max_off));
    Some(PaneScrollbar {
        track_x: px + pw + 5, track_y: list_y, track_h: list_h,
        thumb_y, thumb_h, max_off, page: list_h,
    })
}

/// v0.0.184 Calendar search-results geometry.
/// Audit: the result-count header was unbounded
/// draw_text, so a long query at font_size 17 ran
/// past the pane (clipped at the window edge, no
/// ellipsis) even at 1120 wide; the empty state
/// used the fixed 600 px box centred at (px+w)/2,
/// so at narrow widths it clipped past the pane
/// and sat spacing_xl/2 right of the pane centre.
/// Neighbour audit at font_size 17 / narrow: the
/// result-row title/sub lines were already
/// pane-bounded but their width pw-20 could go
/// negative, as could the row hit width. Now the
/// header ellipsises inside the pane, the empty
/// box is capped at calendar_search_empty_max_width
/// and centred on the pane (the default 600 px
/// box is exact at 1120 wide), and the row text
/// width is clamped at 0. Pure; CALENDAR_SEARCH
/// logs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SearchGeom {
    header_max_w: i32,
    empty_cx: i32,
    empty_w: i32,
    row_text_w: i32,
}

/// Result-row text inset past the colour dot
/// (existing geometry).
const SEARCH_ROW_TEXT_X: i32 = 20;

fn search_geom(px: i32, pw: i32,
               m: &markhor_theme::Metrics) -> SearchGeom {
    let pw = pw.max(0);
    SearchGeom {
        header_max_w: pw,
        empty_cx: px + pw / 2,
        empty_w: m.calendar_search_empty_max_width.max(0).min(pw),
        row_text_w: (pw - SEARCH_ROW_TEXT_X).max(0),
    }
}

/// v0.0.106 Week-view scroll. Audit: draw_week painted
/// timed cards per column until ey + 44 passed the
/// column bottom and broke, with no scrollbar, wheel
/// or "+N more" summary for the column, so timed
/// events past the column bottom were unreachable in
/// Week view (the scrolling Day view was behind it).
/// Design: the whole timed grid scrolls as one under
/// the fixed day headers + all-day row (macOS week
/// behaviour; one gutter thumb, columns stay aligned
/// in time) rather than seven per-column thumbs in
/// narrow columns. Pixel units, clipped to the timed
/// area, exactly like the Day pane / search list:
/// gutter thumb per scrollbar_visibility (cards keep
/// their width), shared appkit math, one geometry
/// helper for paint + hit-test, thumb drag, track
/// click per scrollbar_click before the other hits,
/// wheel over the timed area only, clamped at both
/// ends, reset on week/view change. Layout identical
/// when every column fits (no thumb).
const WEEK_CARD_H: i32 = 42;
fn week_pitch(m: &markhor_theme::Metrics) -> i32 { m.two_line_row_height }

fn week_content_h(max_timed: usize, m: &markhor_theme::Metrics) -> i32 {
    if max_timed == 0 {
        0
    } else {
        (max_timed as i32 - 1) * week_pitch(&m) + WEEK_CARD_H
    }
}

fn week_max(max_timed: usize, view_h: i32, m: &markhor_theme::Metrics) -> i32 {
    if view_h <= 0 {
        return 0;
    }
    (week_content_h(max_timed, &m) - view_h).max(0)
}

fn week_scrollbar(px: i32, pw: i32, timed_y: i32, view_h: i32, max_off: i32, off: i32) -> Option<PaneScrollbar> {
    if max_off <= 0 || view_h <= 0 {
        return None;
    }
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        timed_y, view_h, view_h, max_off, off.clamp(0, max_off));
    Some(PaneScrollbar {
        track_x: px + pw + 5, track_y: timed_y, track_h: view_h,
        thumb_y, thumb_h, max_off, page: view_h,
    })
}

/// v0.0.170 calendars-list scroll. Audit: the sidebar
/// calendar rows painted unbounded from y=82 at
/// sidebar_row_height pitch and the New Calendar
/// button followed them, so at client h~572 twelve
/// calendars put New Calendar at 472..498 over the
/// Import .ics row (h-82=490) and fourteen ran the
/// rows themselves over Import/Export and New Event;
/// their hits overlapped the bottom buttons. Now the
/// list scrolls in px inside a capped viewport
/// (cal_geom, the v0.0.166-v0.0.169 sidebar pattern):
/// the viewport ends low enough that New Calendar
/// (button_height, the old 6 px gap) stays clear of
/// the Import/Export row by spacing_sm, so the bottom
/// buttons never move or overlap; shared appkit
/// scrollbar math, gutter thumb per
/// scrollbar_visibility, thumb drag (grab offset
/// preserved), track click per scrollbar_click, wheel
/// over the list scrolls it only (3 row pitches per
/// notch via scroll_factor, natural default),
/// PageUp/PageDown page it (Left/Right keep their
/// view-shift meaning; dialog/editor/search own keys
/// first), creating or selecting a calendar reveals
/// its row, hits register only the visible part of a
/// row, clamped at both ends, the retained-scene
/// fingerprint carries the offset + bar visibility.
/// Row pitch is sidebar_row_height and the row height
/// button_height (both the old advances); default
/// geometry is unchanged when the list fits the cap
/// (no thumb, New Calendar where it was).
/// CALENDAR_CALS logs the geometry.
fn cal_pitch(m: &markhor_theme::Metrics) -> i32 { m.sidebar_row_height }
/// Search field + Calendars header (existing geometry).
const CAL_LIST_TOP: i32 = 82;
/// Gap between the last row and New Calendar (existing).
const CAL_NEW_GAP: i32 = 6;
/// Import/Export row top is h - this (existing).
const CAL_FOOT_INSET: i32 = 82;

#[derive(Clone, Copy, Debug)]
struct CalGeom {
    top: i32,
    view_h: i32,
    content_h: i32,
    max_off: i32,
    track_x: i32,
    thumb_y: i32,
    thumb_h: i32,
    page: i32,
    new_y: i32,
    rows: usize,
}

fn cal_geom(sw: i32, h: i32, cals: usize, off: i32, foot_inset: i32,
            m: &markhor_theme::Metrics) -> CalGeom {
    let top = CAL_LIST_TOP;
    let content_h = cals as i32 * cal_pitch(m);
    // Cap: New Calendar below the viewport must stay
    // spacing_sm clear of the Import/Export row.
    let cap = (h - foot_inset.max(0)) - m.spacing_sm.max(0)
        - m.button_height - CAL_NEW_GAP - top;
    let cap = cap.max(cal_pitch(m).min(content_h));
    let view_h = content_h.min(cap).max(0);
    let max_off = (content_h - view_h).max(0);
    let (thumb_y, thumb_h) = if max_off > 0 && view_h > 0 {
        markhor_appkit::scrollbar_thumb(top, view_h, view_h, max_off, off.clamp(0, max_off))
    } else {
        (top, 0)
    };
    CalGeom {
        top,
        view_h,
        content_h,
        max_off,
        // Thumb painted 6 px wide at the sidebar's
        // right edge, clear of the count column.
        track_x: sw - 10,
        thumb_y,
        thumb_h,
        page: view_h,
        new_y: top + view_h + CAL_NEW_GAP,
        rows: cals,
    }
}

/// Offset that reveals calendar row `idx`: scrolls the
/// minimum amount, clamped.
fn cal_reveal(idx: usize, cals: usize, h: i32, off: i32, foot_inset: i32,
              m: &markhor_theme::Metrics) -> i32 {
    let g = cal_geom(0, h, cals, off, foot_inset, m);
    let row_top = idx as i32 * cal_pitch(m);
    let row_bottom = row_top + cal_pitch(m);
    let mut next = off.clamp(0, g.max_off);
    if row_top < next {
        next = row_top;
    } else if row_bottom > next + g.view_h {
        next = row_bottom - g.view_h;
    }
    next.clamp(0, g.max_off)
}

/// v0.0.177 Calendar header geometry. Audit: the
/// Day/Week/Month/Year segmented control was
/// right-aligned at its measured segment width
/// unbounded (seg_x = w - 24 - seg_w * 4), so at
/// narrow widths / font_size 17 it ran left over
/// the period title and into the sidebar, and the
/// Today button was a fixed 70 px that ellipsised
/// at font_size 17. Now: the segments are a
/// bounded_button_row_gap (spacing_xs gaps, the old
/// pitch) inside the pane width left after
/// reserving calendar_header_title_min_width for
/// the title plus a spacing_md gap — a fitting row
/// keeps its exact measured widths (default
/// geometry unchanged, right edge at px + pw -
/// spacing_xs as before), an overflowing row
/// shrinks proportionally, labels ellipsising
/// in-button. The title ellipsises into title_max
/// (heading_box) instead of running under the
/// segments. Today is measured, floored at
/// calendar_today_button_min_width, and the
/// prev/Today/next nav row is bounded inside the
/// pane the same way (spacing_sm gaps, the old
/// offsets). Pure; CALENDAR_HEADER logs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HeaderGeom {
    title_max: i32,
    seg_x: i32,
    seg_widths: [i32; 4],
    seg_natural: i32,
    seg_total: i32,
    nav_widths: [i32; 3],
    today_natural: i32,
    nav_total: i32,
}

fn header_geom(px: i32, pw: i32, seg_btn: i32, today_measured: i32,
               m: &markhor_theme::Metrics) -> HeaderGeom {
    let pw = pw.max(0);
    let seg_btn = seg_btn.max(0);
    let seg_natural = seg_btn * 4 + m.spacing_xs.max(0) * 3;
    let seg_avail = (pw - m.spacing_xs.max(0)
        - m.calendar_header_title_min_width.max(0)
        - m.spacing_md.max(0)).max(0);
    // Degenerate pane: the gaps alone exceed the
    // segment allowance — collapse to zero total so
    // the title minimum still holds.
    let (seg_widths, seg_total) =
        if seg_avail <= m.spacing_xs.max(0) * 3 {
            ([0; 4], 0)
        } else {
            let seg = markhor_appkit::bounded_button_row_gap(
                &[seg_btn; 4], seg_avail, m.spacing_xs, m);
            let widths = [seg[0], seg[1], seg[2], seg[3]];
            let total: i32 = widths.iter().sum::<i32>()
                + m.spacing_xs.max(0) * 3;
            (widths, total)
        };
    let seg_x = px + pw - m.spacing_xs.max(0) - seg_total;
    let title_max = (seg_x - px - m.spacing_md.max(0)).max(0);
    let today_natural = today_measured
        .max(m.calendar_today_button_min_width.max(0));
    // Prev/next chevron buttons keep their old 40 px.
    let (nav_widths, nav_total) =
        if pw <= m.spacing_sm.max(0) * 2 {
            ([0; 3], 0)
        } else {
            let nav = markhor_appkit::bounded_button_row(
                &[40, today_natural, 40], pw, m);
            let widths = [nav[0], nav[1], nav[2]];
            let total: i32 = widths.iter().sum::<i32>()
                + m.spacing_sm.max(0) * 2;
            (widths, total)
        };
    HeaderGeom {
        title_max, seg_x, seg_widths, seg_natural,
        seg_total, nav_widths, today_natural, nav_total,
    }
}

/// v0.0.178 Calendar Year-view geometry. Audit: the
/// 12 mini-months kept natural type sizes whatever
/// the cell size, so at narrow widths / font_size 17
/// (700 wide: 92 px blocks, 13 px cells) month names
/// ellipsised, weekday letters ellipsised into each
/// other and two-digit day numbers collided across
/// cells and rows (v0.0.177 narrow Year capture).
/// Now the mini-month type scales down from measured
/// widths — widest month name into the block, widest
/// weekday letter and widest day into the cell, day type
/// also capped by the cell height — floored at
/// calendar_year_min_font_size and never above the
/// natural role size, so default geometry and type
/// are exact. Pure; CALENDAR_YEAR logs it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct YearGeom {
    block_w: i32,
    block_h: i32,
    header_h: i32,
    wd_h: i32,
    cell_w: i32,
    cell_h: i32,
    heading_font: f64,
    caption_font: f64,
    day_font: f64,
}

fn year_geom(pw: i32, ph: i32, month_w: i32, weekday_w: i32,
             day_w: i32, m: &markhor_theme::Metrics) -> YearGeom {
    let gap = m.spacing_lg.max(0);
    let block_w = ((pw.max(0) - gap * 3) / 4).max(0);
    let block_h = ((ph.max(0) - gap * 2) / 3).max(0);
    let header_h = m.heading_font_size as i32 + m.spacing_sm;
    let wd_h = m.caption_font_size as i32 + m.spacing_xs;
    let cell_w = block_w / 7;
    let cell_h = ((block_h - header_h - wd_h) / 6).max(m.spacing_lg);
    let floor = (m.calendar_year_min_font_size.max(0) as f64).max(1.0);
    // Scale a role size down so its measured width
    // fits the space it gets, one pixel inside it
    // (Pango ellipsises at exact-fit width); the
    // floor wins over the fit at degenerate sizes,
    // the natural size wins over the floor.
    let fit = |font: f64, measured: i32, avail: i32| -> f64 {
        if measured < avail.max(0) || measured <= 0 {
            font
        } else {
            (font * (avail.max(0) - 1).max(0) as f64
                / measured as f64)
                .max(floor.min(font))
        }
    };
    let heading_font = fit(m.heading_font_size, month_w, block_w);
    let caption_font = fit(m.caption_font_size, weekday_w, cell_w);
    let day_font = fit(m.small_font_size, day_w, cell_w)
        .min(((cell_h - m.spacing_xs).max(0) as f64)
            .max(floor.min(m.small_font_size)));
    YearGeom {
        block_w, block_h, header_h, wd_h, cell_w, cell_h,
        heading_font, caption_font, day_font,
    }
}

/// v0.0.179 Calendar sidebar footer geometry. Audit:
/// New Calendar (fixed 128), Import .ics and
/// Export .ics (fixed 100 each) ellipsised at
/// font_size 17 in the fixed 236 sidebar
/// (v0.0.177/v0.0.178 narrow captures). Now every
/// footer button is sized from its measured label
/// (appkit button_width), floored at the
/// calendar_new_button_min_width /
/// calendar_footer_button_min_width tokens so the
/// default geometry is exact, and capped at the
/// sidebar inner width. When the measured
/// Import/Export pair plus the spacing_sm gap no
/// longer fits side by side, the pair stacks
/// full-width (Import above Export, spacing_md
/// row gap — the existing Import/New Event gap)
/// and foot_inset grows by one button row so the
/// calendars-list cap (cal_geom) keeps New Calendar
/// clear of the taller footer. Pure;
/// CALENDAR_FOOTER logs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FooterGeom {
    avail: i32,
    new_w: i32,
    import_w: i32,
    export_w: i32,
    event_w: i32,
    stacked: bool,
    foot_inset: i32,
}

fn footer_geom(sw: i32, new_measured: i32, import_measured: i32,
               export_measured: i32, m: &markhor_theme::Metrics) -> FooterGeom {
    // Sidebar buttons sit at x=14 with a matching
    // right margin (existing geometry).
    let avail = (sw - 28).max(0);
    let new_w = new_measured.max(0)
        .max(m.calendar_new_button_min_width.max(0))
        .min(avail);
    let import_w = import_measured.max(0)
        .max(m.calendar_footer_button_min_width.max(0));
    let export_w = export_measured.max(0)
        .max(m.calendar_footer_button_min_width.max(0));
    let stacked = import_w + m.spacing_sm.max(0) + export_w > avail;
    let (import_w, export_w, foot_inset) = if stacked {
        (avail, avail,
         CAL_FOOT_INSET + m.button_height.max(0) + m.spacing_md.max(0))
    } else {
        (import_w, export_w, CAL_FOOT_INSET)
    };
    FooterGeom {
        avail, new_w, import_w, export_w,
        event_w: avail, stacked, foot_inset,
    }
}

/// Measured footer label widths (button_width) on a
/// scratch surface, for the non-paint callers that
/// need the footer height (list cap / reveal).
fn footer_measured(m: &markhor_theme::Metrics) -> (i32, i32, i32) {
    let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 1, 1)
        .expect("footer measure surface");
    let ctx = cairo::Context::new(&surface).expect("footer measure ctx");
    (
        markhor_appkit::button_width(&ctx, "New Calendar", m),
        markhor_appkit::button_width(&ctx, "Import .ics", m),
        markhor_appkit::button_width(&ctx, "Export .ics", m),
    )
}

/// v0.0.181 Calendar Month-view geometry. Audit:
/// the day number sat in a fixed 22x22 box (today
/// circle r=11) whatever the type size, so at
/// font_size 17 every two-digit day ellipsised to
/// "..." even at 1120 wide (v0.0.179 large
/// captures, adjacent-month days alike), and the
/// "+n more" line was unbounded draw_text that
/// could run into the next cell at narrow widths.
/// Now the day box / today circle is a square
/// sized from the widest measured two-digit day
/// (width + 1 — Pango ellipsises at exact-fit
/// width — and measured height), floored at the
/// calendar_month_day_min_size token so default
/// geometry is exact (22, centre cx+16/cy+15,
/// chips at cy+30), capped inside the cell (the
/// bound wins at degenerate sizes). Event chips
/// start below the grown box (spacing_xs gap)
/// and max_chips is recomputed from that offset;
/// "+n more" ellipsises inside its cell instead
/// of overlapping the neighbour. The weekday
/// header and event-chip titles were already
/// cell-bounded. Pure; CALENDAR_MONTH logs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MonthGeom {
    cell_w: i32,
    cell_h: i32,
    day_d: i32,
    chip_y: i32,
    max_chips: i32,
    more_max_w: i32,
}

fn month_geom(pw: i32, ph: i32, day_w: i32, day_h: i32,
              m: &markhor_theme::Metrics) -> MonthGeom {
    let cell_w = (pw.max(0) / 7).max(0);
    let cell_h = ((ph.max(0) - 24) / 6).max(0);
    let desired = m.calendar_month_day_min_size.max(0)
        .max(day_w.max(0) + 1)
        .max(day_h.max(0));
    // Inside the cell: 5 px insets each side (the
    // chip inset), box top at cy+4 with a matching
    // bottom margin.
    let cap = (cell_w - 10).max(0).min((cell_h - 8).max(0));
    let day_d = desired.min(cap);
    let chip_y = 4 + day_d + m.spacing_xs.max(0);
    let max_chips = ((cell_h - chip_y - 2) / 23).max(0);
    MonthGeom {
        cell_w, cell_h, day_d, chip_y, max_chips,
        more_max_w: (cell_w - 16).max(0),
    }
}

/// Chips actually shown in a Month cell with
/// `evs` events: when the "+n more" line would
/// not fit under the last chip row inside the
/// cell, it takes that row instead (the line
/// used to paint over the next row's day
/// number — visible in the first v0.0.181
/// captures at cell_h 68). Pure.
fn month_shown_chips(evs: usize, g: &MonthGeom, more_h: i32) -> usize {
    let max = g.max_chips.max(0) as usize;
    if evs <= max {
        return evs;
    }
    // more_h is the measured "+n more" ink height.
    if g.chip_y + g.max_chips * 23 + more_h.max(0) <= g.cell_h - 2 {
        max
    } else {
        max.saturating_sub(1)
    }
}

/// v0.0.182 Calendar Week-view geometry. Audit:
/// the today circle was a fixed r=13 while its day
/// number is heading type in a full-column box, so
/// at font_size 17 a two-digit today spilled
/// outside the circle (and into the weekday label
/// above it). Neighbour audit at font_size 17 /
/// narrow: weekday and day-number headings and the
/// all-day chip / timed-card titles and times were
/// already column-bounded, but the all-day
/// "+n more" line was unbounded draw_text that ran
/// into the next column and painted over the timed
/// cards below it (no row was reserved for it).
/// Week has no hour labels or now-line. Now the
/// day box / today circle is a square sized from
/// the widest measured two-digit day (width + 1 —
/// Pango ellipsises at exact-fit width — and
/// measured height), floored at the
/// calendar_week_day_min_size token so default
/// geometry is exact (26, top gy+27, centre
/// gy+40, chips at gy+60), capped inside the
/// column (the bound wins at degenerate sizes).
/// The box grows downward from its fixed top and
/// the header (all-day row + timed grid) shifts
/// below it with a spacing_xs gap, so a grown
/// circle never overlaps the weekday label or the
/// chips. An overflowing all-day row reserves a
/// measured "+n more" row inside all_day_h and
/// the line ellipsises inside its column. Pure;
/// CALENDAR_WEEK logs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WeekGeom {
    col_w: i32,
    day_d: i32,
    day_top: i32,
    header_h: i32,
    all_day_rows: i32,
    all_day_h: i32,
    more_max_w: i32,
    overflow: bool,
}

fn week_geom(pw: i32, day_w: i32, day_h: i32,
             max_all_day: usize, more_h: i32,
             m: &markhor_theme::Metrics) -> WeekGeom {
    let col_w = (pw.max(0) / 7).max(0);
    let desired = m.calendar_week_day_min_size.max(0)
        .max(day_w.max(0) + 1)
        .max(day_h.max(0));
    // Inside the column: 5 px insets each side
    // (the chip inset).
    let day_d = desired.min((col_w - 10).max(0));
    // Existing geometry: weekday at gy+8, day box
    // top gy+27, all-day chips at gy+60.
    let day_top = 27;
    let header_h = 60.max(day_top + day_d + m.spacing_xs.max(0));
    let chip_h = m.small_font_size.ceil() as i32 + 2 * m.spacing_sm.max(0) + m.spacing_xs.max(0);
    let all_day_rows = max_all_day.min(3) as i32;
    let overflow = max_all_day > all_day_rows as usize;
    let all_day_h = if all_day_rows == 0 {
        0
    } else if overflow {
        all_day_rows * chip_h + more_h.max(0) + m.spacing_xs.max(0)
    } else {
        all_day_rows * chip_h + m.spacing_sm.max(0)
    };
    WeekGeom {
        col_w, day_d, day_top, header_h,
        all_day_rows, all_day_h,
        more_max_w: (col_w - 16).max(0),
        overflow,
    }
}

/// v0.0.183 Calendar Day-view geometry. Audit:
/// the timed card kept a fixed 120 px time column
/// with the title at a fixed px+140 offset, so at
/// font_size 17 every time range ellipsised
/// ("08:08-1...") even at 1120 wide, and at narrow
/// widths the title column was squeezed by the
/// fixed offset (its width pw-156 could go
/// negative). Neighbour audit at font_size 17 /
/// narrow: the "All-day" label was unbounded
/// draw_text and its fixed spacing_lg header let
/// the first chip paint over the label's descenders;
/// the empty state used a fixed 600 px box that
/// clipped past a narrow pane; the all-day chip
/// title width could go negative. Title/sub lines
/// were already card-bounded. Now the time column
/// is sized from the widest measured time range
/// (width + 1 — Pango ellipsises at exact-fit
/// width), floored at calendar_day_time_min_width
/// so default geometry is exact (time at +16/120,
/// title at +140, width pw-156), capped so the
/// title keeps calendar_day_title_min_width inside
/// the card (the bound wins at degenerate sizes).
/// The all-day header grows past spacing_lg to the
/// measured label ink height + spacing_xs/2, the
/// label ellipsises inside the pane, and the empty
/// state is pane-bounded. Pure; CALENDAR_DAY logs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DayGeom {
    time_x: i32,
    time_col: i32,
    title_x: i32,
    title_w: i32,
    allday_max_w: i32,
    allday_h: i32,
    empty_w: i32,
}

fn day_geom(pw: i32, time_w: i32, allday_ink_h: i32,
            m: &markhor_theme::Metrics) -> DayGeom {
    let pw = pw.max(0);
    let time_x = m.spacing_lg.max(0);
    let gap = m.spacing_xs.max(0);
    let right = m.spacing_lg.max(0);
    let desired = m.calendar_day_time_min_width.max(0)
        .max(time_w.max(0) + 1);
    // Time + title share what the insets and gap
    // leave; preserve the title minimum first.
    let avail = (pw - time_x - gap - right).max(0);
    let reserve = m.calendar_day_title_min_width.max(0).min(avail);
    let time_col = desired.min(avail - reserve);
    let title_x = time_x + time_col + gap;
    DayGeom {
        time_x,
        time_col,
        title_x,
        title_w: (pw - title_x - right).max(0),
        allday_max_w: pw,
        allday_h: m.spacing_lg.max(0)
            .max(allday_ink_h.max(0) + gap / 2),
        empty_w: pw,
    }
}

struct Cal {
    conn: markhor_appkit::Conn,
    win: Window,
    w: i32,
    h: i32,
    theme: LiveTheme,
    icons: markhor_render::IconCache,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    calendars: Vec<CalList>,
    events: Vec<CalEvent>,
    view: View,
    selected: Date,
    query: Field,
    search_focus: bool,
    editor: Option<Editor>,
    status: String,
    menu: markhor_appkit::ContextMenu,
    clip: markhor_appkit::Clipboard,
    menu_event: Option<(String, Date)>,
    menu_day: Option<Date>,
    menu_cal: Option<String>,
    dialog: Option<Dialog>,
    /// r100fix1 date/time picker + editor field index.
    picker: Option<(markhor_appkit::Picker, usize)>,
    last_check: std::time::Instant,
    scene: markhor_render::scene::Scene,
    hits_painted: bool,
    /// v0.0.104 Day-view scroll (pixel units), its thumb
    /// drag, the last-painted pane geometry and max
    /// offset, the day it belongs to (a different day
    /// never opens mid-scroll) and when it last scrolled
    /// (when-scrolling bar).
    day_scroll: i32,
    day_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    day_pane: (i32, i32, i32, i32),
    day_max: i32,
    day_scroll_for: Option<Date>,
    last_day_scroll: std::time::Instant,
    /// v0.0.105 search-results scroll (pixel units),
    /// its thumb drag, last-painted list geometry and
    /// max offset, the query+results it belongs to
    /// (a different query/results never opens
    /// mid-scroll) and when it last scrolled.
    search_scroll: i32,
    search_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    search_pane: (i32, i32, i32, i32),
    search_max: i32,
    search_scroll_for: Option<String>,
    last_search_scroll: std::time::Instant,
    /// v0.0.106 Week-view timed-grid scroll (pixel
    /// units), its thumb drag, last-painted timed-area
    /// geometry and max offset, the week it belongs to
    /// (a different week never opens mid-scroll) and
    /// when it last scrolled.
    week_scroll: i32,
    week_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    week_pane: (i32, i32, i32, i32),
    week_max: i32,
    week_scroll_for: Option<Date>,
    last_week_scroll: std::time::Instant,
    /// v0.0.170 calendars-list scroll state (px offset,
    /// thumb drag tuple, last-scroll instant for the
    /// scrollbar_visibility token, deduped geometry log).
    cal_scroll: i32,
    cal_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_cal_scroll: std::time::Instant,
    cal_log: String,
    /// v0.0.175 deduped label-column geometry log.
    label_log: String,
    /// v0.0.177 deduped header geometry log.
    header_log: String,
    /// v0.0.178 deduped Year-view geometry log.
    year_log: String,
    /// v0.0.179 footer geometry cache, keyed by
    /// (theme generation, sidebar width), plus the
    /// deduped geometry log.
    footer_cache: Option<(u64, i32, FooterGeom, (i32, i32, i32))>,
    footer_log: String,
    /// v0.0.181 deduped Month-view geometry log.
    month_log: String,
    /// v0.0.182 deduped Week-view geometry log.
    week_log: String,
    /// v0.0.183 deduped Day-view geometry log.
    day_log: String,
    /// v0.0.184 deduped search-results geometry log.
    search_log: String,
}

impl Cal {
    fn save(&self) {
        save_store(&self.calendars, &self.events);
    }

    fn cal_visible(&self, id: &str) -> bool {
        self.calendars
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.visible)
            .unwrap_or(true)
    }

    fn cal_colour(&self, id: &str) -> markhor_theme::Rgba {
        markhor_theme::Rgba::rgb(self.cal_colour_hex(id))
    }

    /// Hex twin, for text-bearing fills that need
    /// `markhor_theme::filled_pair` (deepened fill + ink).
    fn cal_colour_hex(&self, id: &str) -> &'static str {
        let name = self
            .calendars
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.colour.as_str())
            .unwrap_or("blue");
        swatch_hex(name)
    }

    fn day_events(&self, d: Date) -> Vec<CalEvent> {
        let mut out: Vec<CalEvent> = self
            .events
            .iter()
            .filter(|e| self.cal_visible(&e.calendar) && occurs_on(e, d))
            .cloned()
            .collect();
        // All-day events first (macOS all-day row), then by time.
        out.sort_by_key(|e| (!e.all_day, e.start));
        out
    }

    fn set_view(&mut self, view: View) {
        // v0.0.104: a view change never opens Day
        // mid-scroll.
        self.day_scroll = 0;
        self.day_sb_drag = None;
        // v0.0.106: nor does Week.
        self.week_scroll = 0;
        self.week_sb_drag = None;
        self.view = view;
        println!(
            "CALENDAR_VIEW view={} selected={}",
            view.name(),
            fmt_date(&self.selected)
        );
    }

    fn day_scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.day_sb_drag.is_some()
                    || self.last_day_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.104 Day scrollbar press: thumb press drags
    /// (grab offset preserved, no jump), track click
    /// pages/jumps per scrollbar_click, only while
    /// shown, checked before the other hits. Inert
    /// outside Day view, under search/editor/dialog, or
    /// when the day fits.
    fn day_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if self.view != View::Day || !self.query.text.is_empty()
            || self.editor.is_some() || self.dialog.is_some() {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.day_scrollbar_shown(&m) {
            return false;
        }
        let (px, gy, pw, ph) = self.day_pane;
        let Some(sb) = day_scrollbar(px, pw, gy, ph, self.day_max, self.day_scroll) else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= sb.track_x + 6 + m.spacing_xs
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_day_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.day_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("CALENDAR_DAY_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.day_scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.day_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.day_scroll = next;
            println!("CALENDAR_DAY_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    fn search_scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.search_sb_drag.is_some()
                    || self.last_search_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.105 search-results scrollbar press: thumb
    /// press drags (grab offset preserved, no jump),
    /// track click pages/jumps per scrollbar_click,
    /// only while shown, checked before the other
    /// hits. Inert with no query, under editor/dialog,
    /// or when every match fits.
    fn search_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if self.query.text.is_empty()
            || self.editor.is_some() || self.dialog.is_some() {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.search_scrollbar_shown(&m) {
            return false;
        }
        let (px, list_y, pw, list_h) = self.search_pane;
        let Some(sb) = search_scrollbar(px, pw, list_y, list_h, self.search_max, self.search_scroll) else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= sb.track_x + 6 + m.spacing_xs
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_search_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.search_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("CALENDAR_SEARCH_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.search_scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.search_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.search_scroll = next;
            println!("CALENDAR_SEARCH_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    fn week_scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.week_sb_drag.is_some()
                    || self.last_week_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.106 Week scrollbar press: thumb press drags
    /// (grab offset preserved, no jump), track click
    /// pages/jumps per scrollbar_click, only while
    /// shown, checked before the other hits. Inert
    /// outside Week view, under search/editor/dialog,
    /// or when every column fits.
    fn week_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if self.view != View::Week || !self.query.text.is_empty()
            || self.editor.is_some() || self.dialog.is_some() {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.week_scrollbar_shown(&m) {
            return false;
        }
        let (px, timed_y, pw, view_h) = self.week_pane;
        let Some(sb) = week_scrollbar(px, pw, timed_y, view_h, self.week_max, self.week_scroll) else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= sb.track_x + 6 + m.spacing_xs
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_week_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.week_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("CALENDAR_WEEK_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.week_scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.week_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.week_scroll = next;
            println!("CALENDAR_WEEK_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    fn cal_scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.cal_sb_drag.is_some()
                    || self.last_cal_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.179: current footer geometry, remeasured
    /// when the theme generation or sidebar width
    /// changes (font_size / sidebar token edits are
    /// live-reloaded through the generation).
    fn footer_now(&mut self) -> (FooterGeom, (i32, i32, i32)) {
        let m = self.theme.metrics.clone();
        let sw = m.calendar_sidebar_width.min(self.w);
        let gen = self.theme.generation;
        if let Some((g, w, fg, measured)) = self.footer_cache {
            if g == gen && w == sw {
                return (fg, measured);
            }
        }
        let measured = footer_measured(&m);
        let fg = footer_geom(sw, measured.0, measured.1, measured.2, &m);
        self.footer_cache = Some((gen, sw, fg, measured));
        (fg, measured)
    }

    fn cal_geom_now(&mut self) -> CalGeom {
        let foot_inset = self.footer_now().0.foot_inset;
        let m = &self.theme.metrics;
        cal_geom(
            m.calendar_sidebar_width.min(self.w),
            self.h,
            self.calendars.len(),
            self.cal_scroll,
            foot_inset,
            m,
        )
    }

    /// Scroll the calendars list by `delta` px, clamped;
    /// logs the offset so proofs can assert reachability.
    fn cal_scroll_by(&mut self, delta: i32) {
        let g = self.cal_geom_now();
        self.cal_scroll = (self.cal_scroll + delta).clamp(0, g.max_off);
        self.last_cal_scroll = std::time::Instant::now();
        println!("CALENDAR_CALS_SCROLL offset={} max={}", self.cal_scroll, g.max_off);
    }

    /// v0.0.170 calendars-list scrollbar press: thumb
    /// press drags (grab offset preserved), track click
    /// pages/jumps per scrollbar_click, only while
    /// shown, checked before the row hits; a dialog or
    /// the editor overlay owns the window.
    fn cal_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if self.dialog.is_some() || self.editor.is_some() {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.cal_scrollbar_shown(&m) {
            return false;
        }
        let sw = m.calendar_sidebar_width.min(self.w);
        let g = self.cal_geom_now();
        if g.max_off <= 0
            || x < g.track_x - m.spacing_xs
            || x >= sw
            || y < g.top
            || y >= g.top + g.view_h
        {
            return false;
        }
        self.last_cal_scroll = std::time::Instant::now();
        if y >= g.thumb_y && y < g.thumb_y + g.thumb_h {
            self.cal_sb_drag =
                Some((y - g.thumb_y, g.top, g.view_h, g.thumb_h, g.max_off));
            println!(
                "CALENDAR_CALS_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.cal_scroll.clamp(0, g.max_off),
                g.max_off,
                y - g.thumb_y
            );
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y,
                g.top,
                g.view_h,
                self.cal_scroll.clamp(0, g.max_off),
                g.max_off,
                g.page,
                m.scrollbar_click == "position",
            );
            self.cal_scroll = next;
            println!("CALENDAR_CALS_SB_TRACK offset={} max={}", next, g.max_off);
        }
        self.draw();
        true
    }

    /// Reveal a calendar's row (create/select can land
    /// past the fold).
    fn reveal_cal(&mut self, idx: usize) {
        let m = self.theme.metrics.clone();
        let foot_inset = self.footer_now().0.foot_inset;
        let next = cal_reveal(idx, self.calendars.len(), self.h,
                              self.cal_scroll, foot_inset, &m);
        if next != self.cal_scroll {
            self.cal_scroll = next;
            self.last_cal_scroll = std::time::Instant::now();
            println!("CALENDAR_CALS_REVEAL index={} offset={}", idx, next);
        }
    }

    fn reveal_cal_id(&mut self, id: &str) {
        if let Some(idx) = self.calendars.iter().position(|c| c.id == id) {
            self.reveal_cal(idx);
        }
    }

    fn open_editor_new(&mut self, date: Date) {
        self.editor = Some(Editor {
            id: None,
            title: Field::new(""),
            date: Field::new(&fmt_date(&date)),
            start: Field::new("09:00"),
            end: Field::new("10:00"),
            location: Field::new(""),
            notes: Field::new(""),
            until: Field::new(""),
            calendar: self
                .calendars
                .first()
                .map(|c| c.id.clone())
                .unwrap_or_else(|| "home".into()),
            recur: "none".into(),
            recur_interval: 1,
            exdates: Vec::new(),
            reminder_min: 15,
            all_day: false,
            end_date: Field::new(&fmt_date(&date)),
            invitees: Field::new(""),
            focus: 0,
        });
        self.search_focus = false;
    }

    fn open_editor(&mut self, id: &str, occurrence: Date) {
        if let Some(e) = self.events.iter().find(|e| e.id == id).cloned() {
            self.selected = occurrence;
            self.editor = Some(Editor {
                id: Some(e.id.clone()),
                title: Field::new(&e.title),
                date: Field::new(&fmt_date(&e.date)),
                start: Field::new(&fmt_time(e.start.0, e.start.1)),
                end: Field::new(&fmt_time(e.end.0, e.end.1)),
                location: Field::new(&e.location),
                notes: Field::new(&e.notes),
                until: Field::new(&e.recur_until.map(|d| fmt_date(&d)).unwrap_or_default()),
                calendar: e.calendar.clone(),
                recur: e.recur.clone(),
                recur_interval: e.recur_interval,
                exdates: e.exdates.clone(),
                reminder_min: e.reminder_min,
                all_day: e.all_day,
                end_date: Field::new(
                    &e.end_date
                        .map(|d| fmt_date(&d))
                        .unwrap_or_else(|| fmt_date(&e.date)),
                ),
                invitees: Field::new(&e.invitees.join(", ")),
                focus: 0,
            });
            self.search_focus = false;
        }
    }

    fn commit_editor(&mut self) {
        let Some(ed) = &self.editor else { return };
        let Some(date) = parse_date(ed.date.text.trim()) else {
            self.status = "Date must be YYYY-MM-DD".into();
            return;
        };
        // Times only required for timed events; all-day keeps
        // whatever was typed (or 09:00-10:00) so toggling back
        // restores them, but they are not displayed/exported.
        let (start, end) = if ed.all_day {
            (
                parse_time(ed.start.text.trim()).unwrap_or((9, 0)),
                parse_time(ed.end.text.trim()).unwrap_or((10, 0)),
            )
        } else {
            match (
                parse_time(ed.start.text.trim()),
                parse_time(ed.end.text.trim()),
            ) {
                (Some(a), Some(b)) => (a, b),
                _ => {
                    self.status = "Times must be HH:MM".into();
                    return;
                }
            }
        };
        let end_date = if ed.all_day {
            let raw = ed.end_date.text.trim();
            if raw.is_empty() {
                Some(date)
            } else {
                match parse_date(raw) {
                    Some(d) if d >= date => Some(d),
                    Some(_) => {
                        self.status = "End date must not be before the start date".into();
                        return;
                    }
                    None => {
                        self.status = "End date must be YYYY-MM-DD".into();
                        return;
                    }
                }
            }
        } else {
            None
        };
        if ed.title.text.trim().is_empty() {
            self.status = "Give the event a title first".into();
            return;
        }
        let until = if ed.until.text.trim().is_empty() {
            None
        } else {
            match parse_date(ed.until.text.trim()) {
                Some(d) => Some(d),
                None => {
                    self.status = "Repeat-until must be YYYY-MM-DD or empty".into();
                    return;
                }
            }
        };
        let ed = self.editor.take().unwrap();
        let ev = CalEvent {
            id: ed.id.clone().unwrap_or_else(|| {
                format!(
                    "evt-{}",
                    markhor_appkit::now_unix() * 1000 + self.events.len() as i64
                )
            }),
            title: ed.title.text.trim().to_string(),
            date,
            start,
            end,
            notes: ed.notes.text.trim().to_string(),
            location: ed.location.text.trim().to_string(),
            calendar: ed.calendar.clone(),
            recur: ed.recur.clone(),
            recur_until: if ed.recur == "none" { None } else { until },
            recur_interval: if ed.recur == "none" { 1 } else { ed.recur_interval },
            reminder_min: ed.reminder_min,
            notified_for: String::new(),
            all_day: ed.all_day,
            end_date,
            invitees: parse_invitees(&ed.invitees.text),
            exdates: if ed.recur == "none" { Vec::new() } else { ed.exdates.clone() },
        };
        if let Some(pos) = self.events.iter().position(|e| e.id == ev.id) {
            println!(
                "CALENDAR_EVENT_UPDATE id={} title={} all_day={} date={} end_date={}",
                ev.id,
                ev.title,
                ev.all_day,
                fmt_date(&ev.date),
                ev.end_date.map(|d| fmt_date(&d)).unwrap_or_default()
            );
            self.events[pos] = ev;
            self.status = "Event updated".into();
        } else {
            println!(
                "CALENDAR_EVENT_NEW id={} title={} all_day={} date={} end_date={}",
                ev.id,
                ev.title,
                ev.all_day,
                fmt_date(&ev.date),
                ev.end_date.map(|d| fmt_date(&d)).unwrap_or_default()
            );
            self.events.push(ev);
            self.status = "Event added".into();
        }
        self.events.sort_by_key(|e| (e.date, e.start));
        self.selected = date;
        self.save();
    }

    fn delete_event(&mut self, id: &str) {
        self.events.retain(|e| e.id != id);
        self.editor = None;
        self.status = "Event deleted".into();
        println!("CALENDAR_EVENT_DELETE id={}", id);
        self.save();
    }

    fn duplicate_event(&mut self, id: &str) {
        if let Some(mut e) = self.events.iter().find(|e| e.id == id).cloned() {
            e.id = format!(
                "evt-{}-copy",
                markhor_appkit::now_unix() * 1000 + self.events.len() as i64
            );
            e.title = format!("{} copy", e.title);
            e.notified_for = String::new();
            self.events.push(e);
            self.events.sort_by_key(|e| (e.date, e.start));
            self.status = "Event duplicated".into();
            self.save();
        }
    }

    fn shift_view(&mut self, dir: i64) {
        self.selected = match self.view {
            View::Day => add_days(self.selected, dir),
            View::Week => add_days(self.selected, dir * 7),
            View::Month => {
                let mut y = self.selected.y;
                let mut m = self.selected.m as i64 + dir;
                while m < 1 {
                    m += 12;
                    y -= 1;
                }
                while m > 12 {
                    m -= 12;
                    y += 1;
                }
                let d = self.selected.d.min(markhor_appkit::days_in_month(y, m as u32));
                Date { y, m: m as u32, d }
            }
            View::Year => {
                let y = self.selected.y + dir as i32;
                let d = self
                    .selected
                    .d
                    .min(markhor_appkit::days_in_month(y, self.selected.m));
                Date {
                    y,
                    m: self.selected.m,
                    d,
                }
            }
        };
    }

    fn week_start(&self) -> Date {
        add_days(
            self.selected,
            -(markhor_appkit::weekday(self.selected.y, self.selected.m, self.selected.d) as i64),
        )
    }

    fn search_results(&self) -> Vec<(CalEvent, Date)> {
        let q = self.query.text.to_lowercase();
        let today = markhor_appkit::now_local().date;
        let mut out = Vec::new();
        for e in &self.events {
            if markhor_core::multi_term_match(
                &[&e.title, &e.location, &e.invitees.join(" "), &e.notes], &q)
            {
                let occ = next_occurrence(e, today).unwrap_or(e.date);
                out.push((e.clone(), occ));
            }
        }
        out.sort_by_key(|(_, d)| *d);
        out
    }
}

impl Cal {
    fn draw_event_chip(
        &mut self,
        ctx: &cairo::Context,
        x: i32,
        y: i32,
        w: i32,
        e: &CalEvent,
        date: Date,
        m: &markhor_theme::Metrics,
        t: &markhor_theme::Theme,
    ) {
        let col = self.cal_colour(&e.calendar);
        // All-day: solid full-width bar in the calendar colour
        // (macOS month all-day chip); timed: tint + dot. The
        // all-day bar carries the title, so it takes the
        // filled pair (fill deepened until its ink clears
        // 4.6:1, yellow keeps black) at full strength — the
        // old raw colour at 0.9 alpha + white measured as
        // low as 1.4:1 (yellow) / 2.0:1 (orange, green).
        let (chip_fill, chip_ink) =
            markhor_theme::filled_pair(self.cal_colour_hex(&e.calendar));
        markhor_render::fill_rounded(
            ctx,
            x as f64,
            y as f64,
            w as f64,
            20.0,
            m.radius_sm,
            if e.all_day {
                chip_fill
            } else {
                col.with_alpha(0.28)
            },
        );
        let text_x = if e.all_day {
            x + m.spacing_sm
        } else {
            ctx.new_path();
            ctx.arc(
                (x + 8) as f64,
                (y + 10) as f64,
                3.5,
                0.0,
                std::f64::consts::TAU,
            );
            markhor_render::set(ctx, col);
            let _ = ctx.fill();
            x + 16
        };
        let label = e.title.clone();
        markhor_render::draw_text_box_vcenter(
            ctx,
            text_x as f64,
            y as f64,
            (x + w - text_x - 2).max(0) as f64,
            20.0,
            &m.font_family,
            m.small_font_size,
            if e.all_day {
                markhor_render::Weight::Semibold
            } else {
                markhor_render::Weight::Normal
            },
            if e.all_day {
                chip_ink
            } else {
                t.colors.c(&t.colors.text)
            },
            &label,
            false,
        );
        self.hits
            .push(x, y, w, 20, &format!("event:{}:{}", e.id, fmt_date(&date)));
    }

    /// v0.0.44: retained-scene draw. Nodes: backdrop /
    /// sidebar / header / content grid / status / editor
    /// overlay / dialog overlay. Typing in search repaints
    /// sidebar + content; selecting a day in the same month
    /// repaints content only; editor typing repaints the
    /// overlay only; an unchanged frame paints/presents 0.
    fn draw(&mut self) {
        // R273: undo/redo affordance — menus published
        // once all-enabled; now real field state per draw
        // (publish_state dedupes unchanged trees).
        {
            let field = if let Some(ed) = &self.editor {
                Some(ed.field(ed.focus))
            } else if self.search_focus {
                Some(&self.query)
            } else {
                None
            };
            let (can_undo, can_redo, has_sel, has_text) = match field {
                Some(f) => (f.can_undo(), f.can_redo(), f.sel().is_some(), !f.text.is_empty()),
                None => (false, false, false, false),
            };
            markhor_appkit::appmenu::publish_state(&self.conn, self.win,
                &self.menubar(), &|a| match a {
                    "edit:undo" => can_undo,
                    "edit:redo" => can_redo,
                    "edit:cut" | "edit:copy" => has_sel,
                    "edit:paste" => field.is_some(),
                    "edit:select-all" => has_text,
                    _ => true,
                });
        }
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (w, h) = (self.w, self.h);
        let gen = self.theme.generation;
        let sw = m.calendar_sidebar_width.min(w);
        // v0.0.170: deletions/resizing cannot strand
        // the calendars-list offset past the end.
        let foot_inset = self.footer_now().0.foot_inset;
        let cal_max = cal_geom(sw, h, self.calendars.len(), self.cal_scroll,
                               foot_inset, &m).max_off;
        self.cal_scroll = self.cal_scroll.clamp(0, cal_max);
        let field_fp = |f: &Field| format!("{}|{}|{:?}", f.text, f.cursor, f.sel());
        let caret = markhor_appkit::caret_visible(&m, markhor_appkit::monotonic_ms());
        let today = markhor_appkit::now_local().date;
        let base = |id: u64, b: Bounds, extra: &dyn Fn(&mut VersionBuilder)| -> NodeSpec {
            let mut v = VersionBuilder::new();
            v.u64(gen).str(&t.mode).u64(id);
            extra(&mut v);
            NodeSpec::new(id, b, v.finish())
        };
        let mut specs: Vec<NodeSpec> = Vec::new();
        specs.push(base(1, Bounds::new(0, 0, w, h), &|_| {}));
        {
            let b = Bounds::new(0, 0, sw, h);
            let ctl = self.ctl_fp(b);
            let counts: Vec<String> = self.calendars.iter()
                .map(|c| self.events.iter().filter(|e| e.calendar == c.id).count().to_string())
                .collect();
            let side = (field_fp(&self.query), self.search_focus,
                format!("{:?}", self.calendars), counts.join(","),
                self.cal_scroll, self.cal_scrollbar_shown(&m));
            specs.push(base(2, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&side.0).bool(side.1).bool(caret && side.1)
                    .str(&side.2).str(&side.3).i32(side.4).bool(side.5);
            }));
        }
        {
            let b = Bounds::new(sw, 0, (w - sw).max(0), 96.min(h));
            let ctl = self.ctl_fp(b);
            let title = match self.view {
                View::Year => format!("{}", self.selected.y),
                View::Month => markhor_appkit::fmt_month_year(self.selected.y, self.selected.m),
                View::Week => {
                    let ws = self.week_start();
                    let we = add_days(ws, 6);
                    format!("{} {} \u{2013} {} {} {}", ws.d, markhor_appkit::MONTHS[(ws.m - 1) as usize],
                        we.d, markhor_appkit::MONTHS[(we.m - 1) as usize], we.y)
                }
                View::Day => markhor_appkit::fmt_date_long(&self.selected),
            };
            let view = self.view.name();
            specs.push(base(3, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(view).str(&title);
            }));
        }
        {
            let b = Bounds::new(sw, 96.min(h), (w - sw).max(0), (h - 132).max(0));
            let ctl = self.ctl_fp(b);
            let content = (self.view.name(), fmt_date(&self.selected), self.query.text.clone(),
                format!("{:?}", self.events), format!("{:?}", self.calendars), fmt_date(&today),
                // v0.0.104: Day scroll offset + when-scrolling
                // bar visibility, or the retained node never
                // repaints on scroll.
                self.day_scroll, self.day_scrollbar_shown(&m),
                // v0.0.105: search scroll offset + bar
                // visibility, same retained-scene lesson.
                self.search_scroll, self.search_scrollbar_shown(&m),
                // v0.0.106: Week scroll offset + bar
                // visibility, same retained-scene lesson.
                self.week_scroll, self.week_scrollbar_shown(&m));
            specs.push(base(4, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(content.0).str(&content.1).str(&content.2)
                    .str(&content.3).str(&content.4).str(&content.5)
                    .i32(content.6).bool(content.7)
                    .i32(content.8).bool(content.9)
                    .i32(content.10).bool(content.11);
            }));
        }
        {
            let b = Bounds::new(sw, (h - 36).max(0), (w - sw).max(0), 36.min(h));
            let ctl = self.ctl_fp(b);
            let status = self.status.clone();
            specs.push(base(5, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&status);
            }));
        }
        if let Some(ed) = &self.editor {
            let b = Bounds::new(0, 0, w, h);
            let ctl = self.ctl_fp(b);
            let e = (ed.id.clone().unwrap_or_default(), field_fp(&ed.title), field_fp(&ed.date),
                field_fp(&ed.start), field_fp(&ed.end), field_fp(&ed.location),
                field_fp(&ed.notes), field_fp(&ed.until), field_fp(&ed.end_date), field_fp(&ed.invitees),
                ed.calendar.clone(), ed.recur.clone(), ed.reminder_min, ed.all_day, ed.focus,
                format!("{:?}", self.calendars));
            specs.push(base(6, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&e.0).str(&e.1).str(&e.2).str(&e.3).str(&e.4)
                    .str(&e.5).str(&e.6).str(&e.7).str(&e.8).str(&e.9).str(&e.10)
                    .i64(e.12).bool(e.13).u64(e.14 as u64).bool(caret).str(&e.15).str(&e.11);
            }));
        }
        if let Some(dlg) = &self.dialog {
            let b = Bounds::new(0, 0, w, h);
            let ctl = self.ctl_fp(b);
            let d = (dlg.title.clone(), dlg.message.clone(), dlg.kind.clone(),
                dlg.ok_label.clone(), dlg.field.as_ref().map(&field_fp).unwrap_or_default());
            specs.push(base(7, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&d.0).str(&d.1).str(&d.2).str(&d.3).str(&d.4).bool(caret);
            }));
        }
        if let Some((picker, idx)) = &self.picker {
            let b = Bounds::new(0, 0, w, h);
            let fp = picker.fingerprint();
            let idx = *idx;
            specs.push(base(8, b, &move |v: &mut VersionBuilder| {
                v.u64(fp).u64(idx as u64);
            }));
        }
        self.hits_painted = false;
        let bounds: std::collections::HashMap<u64, Bounds> =
            specs.iter().map(|s| (s.id, s.bounds)).collect();
        let mut scene = std::mem::take(&mut self.scene);
        // Present via changed-block diff (v0.0.38 pattern):
        // adjacent node damage would otherwise merge into
        // one bounding present.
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
    fn paint_node(&mut self, id: u64, ctx: &cairo::Context, b: markhor_render::scene::Bounds, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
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

    /// v0.0.44 scene: fingerprint of the keyboard-focus
    /// ring for hit regions from the previous frame
    /// intersecting `b`, so a focus change repaints only
    /// the node(s) containing that control. Hover/pressed
    /// are not hashed: this app's controls are the plain
    /// appkit button/field, which render no hover or
    /// pressed state (measured: hashing them repainted
    /// nodes whose pixels never change).
    fn ctl_fp(&self, b: markhor_render::scene::Bounds) -> u64 {
        use markhor_render::scene::VersionBuilder;
        let mut v = VersionBuilder::new();
        for (x, y, w, h, action) in &self.hits.list {
            if *x < b.x + b.w && b.x < x + w && *y < b.y + b.h && b.y < y + h {
                let st = self.tracker.state(&self.hits, action);
                if st.focused {
                    v.str(action).bool(st.focused);
                }
            }
        }
        v.finish()
    }

    fn draw_body(&mut self, ctx: cairo::Context, m: markhor_theme::Metrics, t: markhor_theme::Theme) {
        let (w, h) = (self.w, self.h);
        self.hits.clear();
        {
            markhor_render::set(&ctx, t.colors.c(&t.colors.background));
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
            // Sidebar: search + calendars.
            let sw = m.calendar_sidebar_width;
            markhor_render::set(&ctx, t.colors.c(&t.colors.surface).with_alpha(0.65));
            ctx.rectangle(0.0, 0.0, sw as f64, h as f64);
            let _ = ctx.fill();
            markhor_render::set(&ctx, t.colors.c(&t.colors.border).with_alpha(0.7));
            ctx.rectangle((sw - 1) as f64, 0.0, 1.0, h as f64);
            let _ = ctx.fill();
            markhor_appkit::search_field(
                &ctx, &mut self.hits, 14, 14, sw - 28,
                &self.query.text, self.query.cursor,
                self.search_focus, "Search events",
                "field:search", Some("field:search:clear"), &m, &t);
            markhor_render::draw_text(
                &ctx,
                16.0,
                58.0,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Semibold,
                t.colors.c(&t.colors.text_secondary),
                "Calendars",
            );
            // v0.0.170: the calendars list scrolls in px
            // inside its capped viewport (cal_geom),
            // clipped; rows outside are skipped, partial
            // rows at the edges clip, and hits register
            // only the visible part. When the list fits
            // the cap every row paints exactly where it
            // did before (no thumb).
            let (fg, (new_m, import_m, export_m)) = self.footer_now();
            let cg = cal_geom(sw, h, self.calendars.len(), self.cal_scroll,
                              fg.foot_inset, &m);
            let cal_off = self.cal_scroll.clamp(0, cg.max_off);
            let log = format!(
                "calendars={} rows={} top={} view_h={} content_h={} max_off={} offset={} thumb_y={} thumb_h={} track_x={} new_y={}",
                self.calendars.len(), cg.rows, cg.top, cg.view_h, cg.content_h,
                cg.max_off, cal_off, cg.thumb_y, cg.thumb_h, cg.track_x, cg.new_y);
            if log != self.cal_log {
                println!("CALENDAR_CALS {}", log);
                self.cal_log = log;
            }
            ctx.save().unwrap();
            ctx.rectangle(0.0, cg.top as f64, sw as f64, cg.view_h as f64);
            ctx.clip();
            for (i, cal) in self.calendars.clone().into_iter().enumerate() {
                let y = cg.top - cal_off + i as i32 * cal_pitch(&m);
                if y + m.button_height <= cg.top || y >= cg.top + cg.view_h {
                    continue;
                }
                // Visibility checkbox.
                markhor_render::stroke_rounded(
                    &ctx,
                    16.0,
                    (y + 5) as f64,
                    16.0,
                    16.0,
                    m.radius_xs,
                    t.colors.c(&t.colors.text_secondary),
                    1.3,
                );
                if cal.visible {
                    // Checkmark on the calendar colour: the
                    // filled pair, not raw swatch + white
                    // (1.4-3.7:1 across the palette). The dot
                    // beside it keeps the true colour.
                    let (box_fill, box_ink) =
                        markhor_theme::filled_pair(swatch_hex(&cal.colour));
                    markhor_render::fill_rounded(
                        &ctx,
                        16.0,
                        (y + 5) as f64,
                        16.0,
                        16.0,
                        m.radius_xs,
                        box_fill,
                    );
                    markhor_render::draw_text_box_vcenter(
                        &ctx,
                        16.0,
                        (y + 5) as f64,
                        16.0,
                        16.0,
                        &m.font_family,
                        10.0,
                        markhor_render::Weight::Bold,
                        box_ink,
                        "✓",
                        true,
                    );
                }
                markhor_appkit::draw_dot(&ctx, 44.0, (y + 13) as f64,
                    markhor_appkit::DOT_R_LARGE + 0.5,
                    swatch_rgba(&cal.colour));
                let count = self.events.iter().filter(|e| e.calendar == cal.id).count();
                let name_col = if cal.visible {
                    t.colors.c(&t.colors.text)
                } else {
                    t.colors.c(&t.colors.text_secondary)
                };
                markhor_render::draw_text_box_vcenter(
                    &ctx,
                    56.0,
                    y as f64,
                    (sw - 96) as f64,
                    m.button_height as f64,
                    &m.font_family,
                    m.font_size,
                    markhor_render::Weight::Normal,
                    name_col,
                    &cal.name,
                    false,
                );
                markhor_appkit::draw_sidebar_count(&ctx, (sw - 12) as f64,
                    y as f64, m.button_height as f64, count, &m, &t);
                // Visible-part hits only.
                let hy = y.max(cg.top);
                let vh = (y + m.button_height).min(cg.top + cg.view_h) - hy;
                if vh >= m.spacing_sm {
                    self.hits.push(12, hy, 24, vh, &format!("cal-toggle:{}", cal.id));
                    self.hits.push(40, hy, sw - 52, vh, &format!("cal:{}", cal.id));
                }
            }
            ctx.restore().unwrap();
            // v0.0.170 calendars-list scrollbar thumb
            // (shared geometry with the press hit-test).
            if cg.max_off > 0 && self.cal_scrollbar_shown(&m) {
                markhor_render::fill_rounded(
                    &ctx,
                    cg.track_x as f64,
                    cg.thumb_y as f64,
                    6.0,
                    cg.thumb_h as f64,
                    m.radius_xs,
                    t.colors.c(&t.colors.text_secondary).with_alpha(0.7),
                );
            }
            // v0.0.179: measured footer (footer_geom) —
            // labels stay whole at large text; the
            // Import/Export pair stacks when it no
            // longer fits side by side.
            let flog = format!(
                "sw={} avail={} new_w={} import_w={} export_w={} event_w={} stacked={} foot_inset={} new_measured={} import_measured={} export_measured={} new_y={} import_y={} export_y={}",
                sw, fg.avail, fg.new_w, fg.import_w, fg.export_w,
                fg.event_w, fg.stacked as i32, fg.foot_inset,
                new_m, import_m, export_m, cg.new_y,
                if fg.stacked {
                    h - CAL_FOOT_INSET - m.button_height - m.spacing_md
                } else {
                    h - CAL_FOOT_INSET
                },
                h - CAL_FOOT_INSET);
            if flog != self.footer_log {
                println!("CALENDAR_FOOTER {}", flog);
                self.footer_log = flog;
            }
            markhor_appkit::button(
                &ctx,
                &mut self.hits,
                14,
                cg.new_y,
                fg.new_w,
                "New Calendar",
                false,
                "cal:new",
                &m,
                &t,
            );
            if fg.stacked {
                markhor_appkit::button(
                    &ctx,
                    &mut self.hits,
                    14,
                    h - CAL_FOOT_INSET - m.button_height - m.spacing_md,
                    fg.import_w,
                    "Import .ics",
                    false,
                    "import",
                    &m,
                    &t,
                );
            } else {
                markhor_appkit::button(
                    &ctx,
                    &mut self.hits,
                    14,
                    h - CAL_FOOT_INSET,
                    fg.import_w,
                    "Import .ics",
                    false,
                    "import",
                    &m,
                    &t,
                );
            }
            markhor_appkit::button(
                &ctx,
                &mut self.hits,
                if fg.stacked {
                    14
                } else {
                    14 + fg.import_w + m.spacing_sm.max(0)
                },
                h - CAL_FOOT_INSET,
                fg.export_w,
                "Export .ics",
                false,
                "export",
                &m,
                &t,
            );
            markhor_appkit::button(
                &ctx,
                &mut self.hits,
                14,
                h - 44,
                fg.event_w,
                "New Event",
                true,
                "new",
                &m,
                &t,
            );
            // Main header.
            let px = sw + m.spacing_xl;
            let pw = w - px - m.spacing_xl;
            let title = match self.view {
                View::Year => format!("{}", self.selected.y),
                View::Month => markhor_appkit::fmt_month_year(self.selected.y, self.selected.m),
                View::Week => {
                    let ws = self.week_start();
                    let we = add_days(ws, 6);
                    format!(
                        "{} {} – {} {} {}",
                        ws.d,
                        markhor_appkit::MONTHS[(ws.m - 1) as usize],
                        we.d,
                        markhor_appkit::MONTHS[(we.m - 1) as usize],
                        we.y
                    )
                }
                View::Day => markhor_appkit::fmt_date_long(&self.selected),
            };
            // Segmented view control + nav, right-aligned.
            // v0.0.49: segment width measured from the widest
            // label ("Month" ellipsised to "Mo..." at 64).
            // v0.0.177: bounded inside the pane with the
            // title minimum reserved (header_geom); the
            // title ellipsises into what remains.
            let seg_btn = ["Day", "Week", "Month", "Year"]
                .iter()
                .map(|l| markhor_appkit::button_width(&ctx, l, &m))
                .max()
                .unwrap_or(64);
            let hg = header_geom(
                px, pw, seg_btn,
                markhor_appkit::button_width(&ctx, "Today", &m), &m);
            let hlog = format!(
                "px={} pw={} title_max={} seg_x={} seg_natural={} seg_total={} seg_w0={} seg_w1={} seg_w2={} seg_w3={} today_natural={} today_w={} nav_total={}",
                px, pw, hg.title_max, hg.seg_x, hg.seg_natural,
                hg.seg_total, hg.seg_widths[0], hg.seg_widths[1],
                hg.seg_widths[2], hg.seg_widths[3],
                hg.today_natural, hg.nav_widths[1], hg.nav_total);
            if hlog != self.header_log {
                println!("CALENDAR_HEADER {}", hlog);
                self.header_log = hlog;
            }
            markhor_appkit::heading_box(&ctx, px, 14, hg.title_max, &m, &t, &title);
            // R213: joined segmented track centred in the
            // header geometry's segment allowance.
            let seg_labels = ["Day", "Week", "Month", "Year"];
            let seg_actions = ["view:day", "view:week", "view:month", "view:year"];
            let seg_sel = match self.view {
                View::Day => 0, View::Week => 1,
                View::Month => 2, View::Year => 3,
            };
            let seg_total = markhor_appkit::segmented_total(&hg.seg_widths);
            let seg_x = hg.seg_x + (hg.seg_total - seg_total).max(0) / 2;
            let rects = markhor_appkit::draw_segmented(&ctx, seg_x, 14,
                m.button_height, &hg.seg_widths, &seg_labels, seg_sel,
                m.font_size, None, &m, &t);
            for (i, r) in rects.iter().enumerate() {
                self.hits.push(r.0, r.1, r.2, r.3, seg_actions[i]);
            }
            let mut nav_x = px;
            for (i, (label, action)) in
                [("‹", "prev"), ("Today", "today"), ("›", "next")]
                    .iter().enumerate()
            {
                markhor_appkit::button(
                    &ctx, &mut self.hits, nav_x, 52,
                    hg.nav_widths[i], label, false, action, &m, &t,
                );
                nav_x += hg.nav_widths[i] + m.spacing_sm.max(0);
            }
            // R71: obvious primary in the header (was
            // only at the sidebar foot); shown only
            // when it fits whole inside the pane.
            let new_w = markhor_appkit::button_width(&ctx, "+ New Event", &m);
            if nav_x + m.spacing_lg.max(0) + new_w <= px + pw {
                markhor_appkit::button(
                    &ctx, &mut self.hits,
                    nav_x + m.spacing_lg.max(0), 52,
                    new_w, "+ New Event", true, "new", &m, &t,
                );
            }

            let gy = 96;
            if !self.query.text.is_empty() {
                // Search results replace the grid.
                let results = self.search_results();
                // v0.0.184: bounded search geometry
                // (search_geom) instead of the
                // unbounded header draw_text and the
                // fixed 600 px empty box centred at
                // (px+w)/2.
                let sg = search_geom(px, pw, &m);
                let header = format!(
                    "{} result(s) for \"{}\"",
                    results.len(), self.query.text);
                let header_w = markhor_render::text_size(
                    &ctx, &m.font_family, m.font_size,
                    markhor_render::Weight::Semibold, &header)
                    .0.ceil() as i32;
                let slog = format!(
                    "px={} pw={} header_w={} header_max_w={} empty_cx={} empty_w={} row_text_w={} results={}",
                    px, pw, header_w, sg.header_max_w,
                    sg.empty_cx, sg.empty_w, sg.row_text_w,
                    results.len());
                if slog != self.search_log {
                    println!("CALENDAR_SEARCH {}", slog);
                    self.search_log = slog;
                }
                markhor_render::draw_text_box(
                    &ctx,
                    px as f64,
                    gy as f64,
                    sg.header_max_w as f64,
                    &m.font_family,
                    m.font_size,
                    markhor_render::Weight::Semibold,
                    t.colors.c(&t.colors.text_secondary),
                    &header,
                    false,
                );
                // v0.0.105: reset on query/results
                // change, clamp, record list geometry
                // for press/wheel hit-tests. The header
                // stays fixed; rows scroll under it.
                let list_y = gy + 30;
                let list_h = (h - 44 - list_y).max(0);
                let scroll_key = format!("{}\0{}", self.query.text,
                    results.iter().map(|(e, occ)| format!("{}:{}", e.id, fmt_date(occ)))
                        .collect::<Vec<_>>().join(","));
                if self.search_scroll_for.as_deref() != Some(scroll_key.as_str()) {
                    self.search_scroll_for = Some(scroll_key);
                    self.search_scroll = 0;
                    self.search_sb_drag = None;
                }
                self.search_pane = (px, list_y, pw, list_h);
                self.search_max = search_max(results.len(), list_h, &self.theme.metrics);
                self.search_scroll = self.search_scroll.clamp(0, self.search_max);
                if results.is_empty() {
                    markhor_appkit::empty_state_w(
                        &ctx,
                        &mut self.icons,
                        "office-calendar",
                        "No Events Found",
                        "Try a different title, location or note.",
                        sg.empty_cx as f64,
                        (h / 2) as f64,
                        sg.empty_w as f64,
                        &m,
                        &t,
                    );
                }
                // Clip the scrolled rows to the list
                // area; the gutter thumb is painted
                // after the restore.
                ctx.save().unwrap();
                ctx.rectangle(px as f64, list_y as f64, pw as f64, list_h as f64);
                ctx.clip();
                let mut ry = list_y - self.search_scroll;
                for (e, occ) in &results {
                    if ry + search_row_h(&m) <= list_y || ry >= list_y + list_h {
                        ry += search_pitch(&m);
                        continue;
                    }
                    let col = self.cal_colour(&e.calendar);
                    ctx.new_path();
                    ctx.arc(
                        (px + 6) as f64,
                        (ry + 12) as f64,
                        5.0,
                        0.0,
                        std::f64::consts::TAU,
                    );
                    markhor_render::set(&ctx, col);
                    let _ = ctx.fill();
                    markhor_render::draw_text_box_vcenter(
                        &ctx,
                        (px + SEARCH_ROW_TEXT_X) as f64,
                        ry as f64,
                        sg.row_text_w as f64,
                        24.0,
                        &m.font_family,
                        m.font_size,
                        markhor_render::Weight::Semibold,
                        t.colors.c(&t.colors.text),
                        &e.title,
                        false,
                    );
                    let when = if e.all_day {
                        match e.end_date {
                            Some(end) if end > e.date => {
                                format!(
                                    "{} – {} · All-day",
                                    fmt_date(occ),
                                    fmt_date(&add_days(*occ, span_days(e)))
                                )
                            }
                            _ => format!("{} · All-day", fmt_date(occ)),
                        }
                    } else {
                        format!(
                            "{} {}–{}",
                            fmt_date(occ),
                            fmt_time(e.start.0, e.start.1),
                            fmt_time(e.end.0, e.end.1)
                        )
                    };
                    let sub = format!(
                        "{}{}{}",
                        when,
                        if e.location.is_empty() {
                            String::new()
                        } else {
                            format!(" · {}", e.location)
                        },
                        if e.recur == "none" {
                            String::new()
                        } else {
                            format!(" · repeats {}", e.recur)
                        }
                    );
                    markhor_render::draw_text_box_vcenter(
                        &ctx,
                        (px + SEARCH_ROW_TEXT_X) as f64,
                        (ry + 22) as f64,
                        sg.row_text_w as f64,
                        20.0,
                        &m.font_family,
                        m.small_font_size,
                        markhor_render::Weight::Normal,
                        t.colors.c(&t.colors.text_secondary),
                        &sub,
                        false,
                    );
                    // Hit clamped to the list intersection.
                    let hit_y = ry.max(list_y);
                    self.hits.push(
                        px,
                        hit_y,
                        pw.max(0),
                        (ry + search_row_h(&m)).min(list_y + list_h) - hit_y,
                        &format!("event:{}:{}", e.id, fmt_date(occ)),
                    );
                    ry += search_pitch(&m);
                }
                ctx.restore().unwrap();
                if self.search_scrollbar_shown(&m) {
                    if let Some(sb) = search_scrollbar(px, pw, list_y, list_h, self.search_max, self.search_scroll) {
                        markhor_render::fill_rounded(&ctx, sb.track_x as f64, sb.thumb_y as f64, markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0, t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
                    }
                }
            } else {
                // v0.0.105: search closed — never
                // reopen mid-scroll.
                self.search_scroll = 0;
                self.search_sb_drag = None;
                self.search_max = 0;
                self.search_scroll_for = None;
                match self.view {
                    View::Month => self.draw_month(&ctx, px, gy, pw, h - gy - 44, &m, &t),
                    View::Week => self.draw_week(&ctx, px, gy, pw, h - gy - 44, &m, &t),
                    View::Day => self.draw_day(&ctx, px, gy, pw, h - gy - 44, &m, &t),
                    View::Year => self.draw_year(&ctx, px, gy, pw, h - gy - 44, &m, &t),
                }
            }
            markhor_appkit::draw_status_line(&ctx, px as f64,
                (h - markhor_appkit::STATUS_LINE_BOTTOM) as f64, pw as f64,
                &self.status, &m, &t);
            if self.editor.is_some() {
                self.draw_editor(&ctx, w, h, &m, &t);
            }
            if let Some(dlg) = &self.dialog {
                draw_dialog(&ctx, &mut self.hits, w, h, dlg, &m, &t);
            }
            if let Some((picker, _)) = &self.picker {
                picker.paint(&ctx, w, h, &m, &t);
            }
            markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
        }
    }

    fn draw_month(
        &mut self,
        ctx: &cairo::Context,
        px: i32,
        gy: i32,
        pw: i32,
        ph: i32,
        m: &markhor_theme::Metrics,
        t: &markhor_theme::Theme,
    ) {
        // v0.0.181: day box / today circle sized
        // from the widest measured two-digit day
        // (month_geom) instead of the fixed 22 px
        // box that ellipsised two-digit days at
        // font_size 17; chips shift below it and
        // "+n more" is cell-bounded.
        let days = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
        // Width from the layout, height from the
        // ink (layout height is the full line box,
        // 32 px at font_size 17 — the circle only
        // has to contain the digits).
        let measure = |font: f64, weight: markhor_render::Weight, s: &str| {
            let w = markhor_render::text_size(
                ctx, &m.font_family, font, weight, s).0;
            let h = markhor_render::text_ink(
                ctx, &m.font_family, font, weight, s).3;
            (w.ceil() as i32, h.ceil() as i32)
        };
        // Widest two-digit day ("31" is not it — the
        // 1 is narrow; cf. Year view v0.0.178).
        let (day_w, day_h) = (10..=31)
            .map(|d| measure(m.font_size,
                             markhor_render::Weight::Semibold,
                             &d.to_string()))
            .fold((0, 0), |(w, h), (dw, dh)| (w.max(dw), h.max(dh)));
        let weekday_w = days.iter()
            .map(|d| measure(m.small_font_size,
                             markhor_render::Weight::Semibold, d).0)
            .max().unwrap_or(0);
        let more_h = markhor_render::text_ink(
            ctx, &m.font_family, m.small_font_size,
            markhor_render::Weight::Normal, "+9 more").3.ceil() as i32;
        let mg = month_geom(pw, ph, day_w, day_h, m);
        let (cell_w, cell_h) = (mg.cell_w, mg.cell_h);
        let mlog = format!(
            "px={} gy={} pw={} ph={} cell_w={} cell_h={} day_w={} day_h={} day_d={} chip_y={} max_chips={} weekday_w={} more_max_w={} more_h={}",
            px, gy, pw, ph, cell_w, cell_h, day_w, day_h,
            mg.day_d, mg.chip_y, mg.max_chips, weekday_w,
            mg.more_max_w, more_h);
        if mlog != self.month_log {
            println!("CALENDAR_MONTH {}", mlog);
            self.month_log = mlog;
        }
        for (i, d) in days.iter().enumerate() {
            markhor_render::draw_text_box(
                ctx,
                (px + i as i32 * cell_w) as f64,
                gy as f64,
                cell_w as f64,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Semibold,
                t.colors.c(&t.colors.text_secondary),
                d,
                true,
            );
        }
        let first = Date {
            y: self.selected.y,
            m: self.selected.m,
            d: 1,
        };
        let grid_start = add_days(first, -(markhor_appkit::weekday(first.y, first.m, 1) as i64));
        let rows = 6;
        let today = markhor_appkit::now_local().date;
        // Today circle carries the day number: filled
        // pair, never raw accent + white (dark blue
        // #0a84ff measured 3.65:1, yellow 1.4:1).
        let (today_fill, today_ink) = t.colors.accent_pair();
        for i in 0..(rows * 7) {
            let date = add_days(grid_start, i as i64);
            let cx = px + (i % 7) * cell_w;
            let cy = gy + 24 + (i / 7) * cell_h;
            let in_month = date.m == self.selected.m;
            if date == self.selected {
                markhor_render::fill_rounded(
                    ctx,
                    (cx + 2) as f64,
                    (cy + 2) as f64,
                    (cell_w - 4) as f64,
                    (cell_h - 4) as f64,
                    m.selection_radius,
                    t.colors.c(&t.colors.selection).with_alpha(0.3),
                );
            }
            markhor_render::stroke_rounded(
                ctx,
                (cx + 2) as f64,
                (cy + 2) as f64,
                (cell_w - 4) as f64,
                (cell_h - 4) as f64,
                m.selection_radius,
                t.colors.c(&t.colors.border).with_alpha(0.55),
                1.0,
            );
            if date == today {
                ctx.new_path();
                ctx.arc(
                    (cx + 5) as f64 + mg.day_d as f64 / 2.0,
                    (cy + 4) as f64 + mg.day_d as f64 / 2.0,
                    mg.day_d as f64 / 2.0,
                    0.0,
                    std::f64::consts::TAU,
                );
                markhor_render::set(ctx, today_fill);
                let _ = ctx.fill();
            }
            let num_col = if date == today {
                today_ink
            } else if in_month && !markhor_appkit::is_weekend_col((i % 7) as i32) {
                t.colors.c(&t.colors.text)
            } else {
                t.colors.c(&t.colors.text_secondary)
            };
            markhor_render::draw_text_box_vcenter(
                ctx,
                (cx + 5) as f64,
                (cy + 4) as f64,
                mg.day_d as f64,
                mg.day_d as f64,
                &m.font_family,
                m.font_size,
                markhor_render::Weight::Semibold,
                num_col,
                &date.d.to_string(),
                true,
            );
            self.hits
                .push(cx, cy, cell_w, cell_h, &format!("day:{}", fmt_date(&date)));
            let evs = self.day_events(date);
            let max_chips = month_shown_chips(evs.len(), &mg, more_h);
            for (ci, e) in evs.iter().take(max_chips).enumerate() {
                self.draw_event_chip(
                    ctx,
                    cx + 5,
                    cy + mg.chip_y + ci as i32 * 23,
                    cell_w - 10,
                    e,
                    date,
                    m,
                    t,
                );
            }
            if evs.len() > max_chips && mg.max_chips > 0 {
                markhor_render::draw_text_box(
                    ctx,
                    (cx + 8) as f64,
                    (cy + mg.chip_y + max_chips as i32 * 23) as f64,
                    mg.more_max_w as f64,
                    &m.font_family,
                    m.small_font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary),
                    &format!("+{} more", evs.len() - max_chips),
                    false,
                );
            }
        }
    }

    fn draw_week(
        &mut self,
        ctx: &cairo::Context,
        px: i32,
        gy: i32,
        pw: i32,
        ph: i32,
        m: &markhor_theme::Metrics,
        t: &markhor_theme::Theme,
    ) {
        let ws = self.week_start();
        let today = markhor_appkit::now_local().date;
        // Today circle: filled pair (see draw_month).
        let (today_fill, today_ink) = t.colors.accent_pair();
        // Shared all-day row under the day headers (macOS): its
        // height fits the busiest day, capped so timed events
        // keep room; overflow shows as "+n more".
        let chip_h = m.small_font_size.ceil() as i32 + 2 * m.spacing_sm + m.spacing_xs;
        let max_all_day = (0..7)
            .map(|i| {
                self.day_events(add_days(ws, i))
                    .iter()
                    .filter(|e| e.all_day)
                    .count()
            })
            .max()
            .unwrap_or(0);
        // v0.0.182: day box / today circle sized
        // from the widest measured two-digit day
        // (week_geom) instead of the fixed r=13
        // circle a two-digit today spilled out of
        // at font_size 17; the all-day "+n more"
        // row is reserved and column-bounded.
        let measure = |font: f64, weight: markhor_render::Weight, s: &str| {
            let w = markhor_render::text_size(
                ctx, &m.font_family, font, weight, s).0;
            let h = markhor_render::text_ink(
                ctx, &m.font_family, font, weight, s).3;
            (w.ceil() as i32, h.ceil() as i32)
        };
        let (day_w, day_h) = (10..=31)
            .map(|d| measure(m.heading_font_size,
                             markhor_render::Weight::Semibold,
                             &d.to_string()))
            .fold((0, 0), |(w, h), (dw, dh)| (w.max(dw), h.max(dh)));
        let weekday_w = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
            .iter()
            .map(|d| measure(m.small_font_size,
                             markhor_render::Weight::Semibold, d).0)
            .max().unwrap_or(0);
        let more_h = markhor_render::text_ink(
            ctx, &m.font_family, m.small_font_size,
            markhor_render::Weight::Normal, "+9 more").3.ceil() as i32;
        let wg = week_geom(pw, day_w, day_h, max_all_day, more_h, m);
        let (col_w, all_day_rows, all_day_h) =
            (wg.col_w, wg.all_day_rows as usize, wg.all_day_h);
        let wlog = format!(
            "px={} gy={} pw={} ph={} col_w={} day_w={} day_h={} day_d={} day_top={} header_h={} weekday_w={} all_day_rows={} all_day_h={} more_max_w={} more_h={} overflow={}",
            px, gy, pw, ph, col_w, day_w, day_h, wg.day_d,
            wg.day_top, wg.header_h, weekday_w, all_day_rows,
            all_day_h, wg.more_max_w, more_h, wg.overflow as i32);
        if wlog != self.week_log {
            println!("CALENDAR_WEEK {}", wlog);
            self.week_log = wlog;
        }
        // v0.0.106: the timed grid below the fixed
        // headers + all-day row scrolls as one; reset
        // on week change, clamp, record timed-area
        // geometry for press/wheel hit-tests. Content
        // height is the busiest column's timed stack.
        let timed_y = gy + wg.header_h + 4 + all_day_h;
        let view_h = (gy + ph - timed_y).max(0);
        let max_timed = (0..7)
            .map(|i| {
                self.day_events(add_days(ws, i))
                    .iter()
                    .filter(|e| !e.all_day)
                    .count()
            })
            .max()
            .unwrap_or(0);
        if self.week_scroll_for != Some(ws) {
            self.week_scroll_for = Some(ws);
            self.week_scroll = 0;
            self.week_sb_drag = None;
        }
        self.week_pane = (px, timed_y, pw, view_h);
        self.week_max = week_max(max_timed, view_h, &self.theme.metrics);
        self.week_scroll = self.week_scroll.clamp(0, self.week_max);
        for i in 0..7 {
            let date = add_days(ws, i);
            let cx = px + i as i32 * col_w;
            let is_today = date == today;
            let is_sel = date == self.selected;
            if is_sel {
                markhor_render::fill_rounded(
                    ctx,
                    (cx + 2) as f64,
                    gy as f64,
                    (col_w - 4) as f64,
                    ph as f64,
                    m.selection_radius,
                    t.colors.c(&t.colors.selection).with_alpha(0.22),
                );
            }
            markhor_render::stroke_rounded(
                ctx,
                (cx + 2) as f64,
                gy as f64,
                (col_w - 4) as f64,
                ph as f64,
                m.selection_radius,
                t.colors.c(&t.colors.border).with_alpha(0.55),
                1.0,
            );
            let wd = &markhor_appkit::WEEKDAYS[markhor_appkit::weekday(date.y, date.m, date.d)][..3];
            markhor_render::draw_text_box(
                ctx,
                cx as f64,
                (gy + 8) as f64,
                col_w as f64,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Semibold,
                t.colors.c(&t.colors.text_secondary),
                wd,
                true,
            );
            if is_today {
                ctx.new_path();
                ctx.arc(
                    (cx + col_w / 2) as f64,
                    (gy + wg.day_top) as f64 + wg.day_d as f64 / 2.0,
                    wg.day_d as f64 / 2.0,
                    0.0,
                    std::f64::consts::TAU,
                );
                markhor_render::set(ctx, today_fill);
                let _ = ctx.fill();
            }
            let num_col = if is_today {
                today_ink
            } else {
                t.colors.c(&t.colors.text)
            };
            markhor_render::draw_text_box_vcenter(
                ctx,
                (cx + (col_w - wg.day_d) / 2) as f64,
                (gy + wg.day_top) as f64,
                wg.day_d as f64,
                wg.day_d as f64,
                &m.font_family,
                m.heading_font_size,
                markhor_render::Weight::Semibold,
                num_col,
                &date.d.to_string(),
                true,
            );
            self.hits
                .push(cx, gy, col_w, wg.header_h, &format!("day:{}", fmt_date(&date)));
            let evs = self.day_events(date);
            // All-day chips in the shared row.
            let all_day: Vec<&CalEvent> = evs.iter().filter(|e| e.all_day).collect();
            for (ci, e) in all_day.iter().take(all_day_rows).enumerate() {
                self.draw_event_chip(
                    ctx,
                    cx + 5,
                    gy + wg.header_h + ci as i32 * chip_h,
                    col_w - 10,
                    e,
                    date,
                    m,
                    t,
                );
            }
            if all_day.len() > all_day_rows && all_day_rows > 0 {
                markhor_render::draw_text_box(
                    ctx,
                    (cx + 8) as f64,
                    (gy + wg.header_h + all_day_rows as i32 * chip_h) as f64,
                    wg.more_max_w as f64,
                    &m.font_family,
                    m.small_font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary),
                    &format!("+{} more", all_day.len() - all_day_rows),
                    false,
                );
            }
            if all_day_h > 0 {
                markhor_render::set(ctx, t.colors.c(&t.colors.border).with_alpha(0.55));
                ctx.rectangle(
                    (cx + 2) as f64,
                    (gy + wg.header_h + all_day_h) as f64,
                    (col_w - 4) as f64,
                    1.0,
                );
                let _ = ctx.fill();
            }
        }
        // v0.0.106: timed cards, clipped to the timed
        // area and offset by the grid scroll; never
        // break — cards past the column bottom stay
        // reachable by scrolling. The gutter thumb is
        // painted after the restore.
        ctx.save().unwrap();
        ctx.rectangle(px as f64, timed_y as f64, pw as f64, view_h as f64);
        ctx.clip();
        for i in 0..7 {
            let date = add_days(ws, i);
            let cx = px + i as i32 * col_w;
            let evs = self.day_events(date);
            let timed: Vec<&CalEvent> = evs.iter().filter(|e| !e.all_day).collect();
            let mut ey = timed_y - self.week_scroll;
            if timed.is_empty() && !evs.iter().any(|e| e.all_day) {
                markhor_render::draw_text_box(
                    ctx,
                    cx as f64,
                    ey as f64,
                    col_w as f64,
                    &m.font_family,
                    m.small_font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary),
                    "—",
                    true,
                );
            }
            for e in &timed {
                if ey + WEEK_CARD_H <= timed_y || ey >= timed_y + view_h {
                    ey += week_pitch(&m);
                    continue;
                }
                let col = self.cal_colour(&e.calendar);
                markhor_render::fill_rounded(
                    ctx,
                    (cx + 5) as f64,
                    ey as f64,
                    (col_w - 10) as f64,
                    WEEK_CARD_H as f64,
                    m.radius_sm,
                    col.with_alpha(0.28),
                );
                ctx.rectangle((cx + 5) as f64, ey as f64, 3.0, WEEK_CARD_H as f64);
                markhor_render::set(ctx, col);
                let _ = ctx.fill();
                markhor_render::draw_text_box_vcenter(
                    ctx,
                    (cx + 12) as f64,
                    ey as f64,
                    (col_w - 16) as f64,
                    21.0,
                    &m.font_family,
                    m.small_font_size,
                    markhor_render::Weight::Semibold,
                    t.colors.c(&t.colors.text),
                    &e.title,
                    false,
                );
                markhor_render::draw_text_box_vcenter(
                    ctx,
                    (cx + 12) as f64,
                    (ey + 20) as f64,
                    (col_w - 16) as f64,
                    20.0,
                    &m.font_family,
                    m.small_font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary),
                    &format!(
                        "{}–{}",
                        fmt_time(e.start.0, e.start.1),
                        fmt_time(e.end.0, e.end.1)
                    ),
                    false,
                );
                // Hit clamped to the timed-area
                // intersection.
                let hit_y = ey.max(timed_y);
                self.hits.push(
                    cx + 5,
                    hit_y,
                    col_w - 10,
                    (ey + WEEK_CARD_H).min(timed_y + view_h) - hit_y,
                    &format!("event:{}:{}", e.id, fmt_date(&date)),
                );
                ey += week_pitch(&m);
            }
        }
        ctx.restore().unwrap();
        if self.week_scrollbar_shown(m) {
            if let Some(sb) = week_scrollbar(px, pw, timed_y, view_h, self.week_max, self.week_scroll) {
                markhor_render::fill_rounded(ctx, sb.track_x as f64, sb.thumb_y as f64, markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0, t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
            }
        }
    }

    fn draw_day(
        &mut self,
        ctx: &cairo::Context,
        px: i32,
        gy: i32,
        pw: i32,
        ph: i32,
        m: &markhor_theme::Metrics,
        t: &markhor_theme::Theme,
    ) {
        let evs = self.day_events(self.selected);
        let all_day: Vec<&CalEvent> = evs.iter().filter(|e| e.all_day).collect();
        let timed: Vec<&CalEvent> = evs.iter().filter(|e| !e.all_day).collect();
        // v0.0.104: reset on day change, clamp, record
        // pane geometry for press/wheel hit-tests.
        if self.day_scroll_for != Some(self.selected) {
            self.day_scroll_for = Some(self.selected);
            self.day_scroll = 0;
            self.day_sb_drag = None;
        }
        self.day_pane = (px, gy, pw, ph);
        // v0.0.183: measured Day geometry (day_geom)
        // instead of the fixed 120 px time column /
        // px+140 title offset that ellipsised every
        // time range at font_size 17. The widest
        // possible range is bounded by the widest
        // measured digit (8 digits, 2 colons, the
        // en-dash; kerning only narrows it), so the
        // column is stable across days.
        let measure = |font: f64, weight: markhor_render::Weight, s: &str| {
            markhor_render::text_size(ctx, &m.font_family, font, weight, s)
                .0.ceil() as i32
        };
        let digit_w = (0..=9)
            .map(|d| measure(m.font_size,
                             markhor_render::Weight::Semibold,
                             &d.to_string()))
            .max().unwrap_or(0);
        let time_w = 8 * digit_w
            + 2 * measure(m.font_size, markhor_render::Weight::Semibold, ":")
            + measure(m.font_size, markhor_render::Weight::Semibold, "\u{2013}");
        let allday_w = measure(m.small_font_size,
                               markhor_render::Weight::Semibold, "All-day");
        let allday_ink_h = markhor_render::text_ink(
            ctx, &m.font_family, m.small_font_size,
            markhor_render::Weight::Semibold, "All-day").3.ceil() as i32;
        let dg = day_geom(pw, time_w, allday_ink_h, m);
        let dlog = format!(
            "px={} gy={} pw={} ph={} time_w={} time_col={} time_x={} title_x={} title_w={} allday_w={} allday_max_w={} allday_h={} empty_w={} all_day={} timed={} empty={}",
            px, gy, pw, ph, time_w, dg.time_col, dg.time_x,
            dg.title_x, dg.title_w, allday_w, dg.allday_max_w,
            dg.allday_h, dg.empty_w, all_day.len(), timed.len(),
            evs.is_empty() as i32);
        if dlog != self.day_log {
            println!("CALENDAR_DAY {}", dlog);
            self.day_log = dlog;
        }
        self.day_max = day_max(all_day.len(), timed.len(), dg.allday_h, m.spacing_sm, ph);
        self.day_scroll = self.day_scroll.clamp(0, self.day_max);
        if evs.is_empty() {
            markhor_appkit::empty_state_w(
                ctx,
                &mut self.icons,
                "office-calendar",
                "No Events",
                "Click New Event to add one for this day.",
                (px + pw / 2) as f64,
                (gy + ph / 2 - 20) as f64,
                dg.empty_w as f64,
                m,
                t,
            );
            return;
        }
        // Clip the scrolled content to the pane; the
        // gutter thumb is painted after the restore.
        ctx.save().unwrap();
        ctx.rectangle(px as f64, gy as f64, pw as f64, ph as f64);
        ctx.clip();
        let mut y = gy + 6 - self.day_scroll;
        if !all_day.is_empty() {
            // All-day row at the top (macOS), solid chips.
            markhor_render::draw_text_box(
                ctx,
                px as f64,
                y as f64,
                dg.allday_max_w as f64,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Semibold,
                t.colors.c(&t.colors.text_secondary),
                "All-day",
                false,
            );
            y += dg.allday_h;
            for e in &all_day {
                // draw_event_chip pushes its own hit;
                // only paint (and hit) chips intersecting
                // the pane, but never break: later chips
                // and cards stay reachable by scrolling.
                if y + DAY_CHIP_H > gy && y < gy + ph {
                    self.draw_event_chip(ctx, px, y, pw, e, self.selected, m, t);
                    // Clamp the chip hit to the pane.
                    if let Some(hit) = self.hits.list.last_mut() {
                        let top = hit.1.max(gy);
                        hit.3 = (hit.1 + hit.3).min(gy + ph) - top;
                        hit.1 = top;
                    }
                }
                y += DAY_CHIP_H + m.spacing_sm;
            }
            y += m.spacing_sm;
        }
        for e in &timed {
            if y + DAY_CARD_H <= gy || y >= gy + ph {
                y += DAY_PITCH;
                continue;
            }
            let col = self.cal_colour(&e.calendar);
            markhor_render::fill_rounded(
                ctx,
                px as f64,
                y as f64,
                pw as f64,
                DAY_CARD_H as f64,
                m.radius_lg,
                t.colors.c(&t.colors.surface).with_alpha(0.8),
            );
            ctx.rectangle(px as f64, y as f64, 4.0, DAY_CARD_H as f64);
            markhor_render::set(ctx, col);
            let _ = ctx.fill();
            markhor_render::draw_text_box_vcenter(
                ctx,
                (px + dg.time_x) as f64,
                y as f64,
                dg.time_col as f64,
                DAY_CARD_H as f64,
                &m.font_family,
                m.font_size,
                markhor_render::Weight::Semibold,
                col,
                &format!(
                    "{}–{}",
                    fmt_time(e.start.0, e.start.1),
                    fmt_time(e.end.0, e.end.1)
                ),
                false,
            );
            markhor_render::draw_text_box_vcenter(
                ctx,
                (px + dg.title_x) as f64,
                (y + 4) as f64,
                dg.title_w as f64,
                26.0,
                &m.font_family,
                m.font_size + 1.0,
                markhor_render::Weight::Semibold,
                t.colors.c(&t.colors.text),
                &e.title,
                false,
            );
            let mut sub = String::new();
            if !e.location.is_empty() {
                sub.push_str(&e.location);
            }
            if e.recur != "none" {
                if !sub.is_empty() {
                    sub.push_str(" · ");
                }
                sub.push_str(&format!("repeats {}", e.recur));
            }
            if e.reminder_min >= 0 {
                if !sub.is_empty() {
                    sub.push_str(" · ");
                }
                let label = REMINDERS
                    .iter()
                    .find(|(v, _)| *v == e.reminder_min)
                    .map(|(_, l)| *l)
                    .unwrap_or("reminder set");
                sub.push_str(label);
            }
            if !e.notes.is_empty() {
                if !sub.is_empty() {
                    sub.push_str(" · ");
                }
                sub.push_str(&e.notes);
            }
            markhor_render::draw_text_box_vcenter(
                ctx,
                (px + dg.title_x) as f64,
                (y + 30) as f64,
                dg.title_w as f64,
                22.0,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                &sub,
                false,
            );
            // Hit clamped to the pane intersection.
            let hit_y = y.max(gy);
            self.hits.push(
                px,
                hit_y,
                pw,
                (y + DAY_CARD_H).min(gy + ph) - hit_y,
                &format!("event:{}:{}", e.id, fmt_date(&self.selected)),
            );
            y += DAY_PITCH;
        }
        ctx.restore().unwrap();
        if self.day_scrollbar_shown(m) {
            if let Some(sb) = day_scrollbar(px, pw, gy, ph, self.day_max, self.day_scroll) {
                markhor_render::fill_rounded(ctx, sb.track_x as f64, sb.thumb_y as f64, markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0, t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
            }
        }
    }

    fn draw_year(
        &mut self,
        ctx: &cairo::Context,
        px: i32,
        gy: i32,
        pw: i32,
        ph: i32,
        m: &markhor_theme::Metrics,
        t: &markhor_theme::Theme,
    ) {
        // 12 mini-months, 4x3 (macOS Year). All geometry derives
        // from the pane size and spacing/font tokens.
        // v0.0.178: type scales down from measured
        // widths to fit block/cell (year_geom) instead
        // of colliding at narrow widths / large text.
        let gap = m.spacing_lg.max(0);
        let measure = |font: f64, weight: markhor_render::Weight, s: &str| {
            markhor_render::text_size(ctx, &m.font_family, font, weight, s)
                .0.ceil() as i32
        };
        let month_w = markhor_appkit::MONTHS.iter()
            .map(|s| measure(m.heading_font_size,
                             markhor_render::Weight::Semibold, s))
            .max().unwrap_or(0);
        let weekday_w = ["M", "T", "W", "T", "F", "S", "S"].iter()
            .map(|s| measure(m.caption_font_size,
                             markhor_render::Weight::Semibold, s))
            .max().unwrap_or(0);
        // Widest two-digit day ("31" is not it — the
        // 1 is narrow; 19/20/28 ellipsised first).
        let day_w = (10..=31)
            .map(|d| measure(m.small_font_size,
                             markhor_render::Weight::Semibold,
                             &d.to_string()))
            .max().unwrap_or(0);
        let yg = year_geom(pw, ph, month_w, weekday_w, day_w, m);
        let (block_w, block_h, header_h, wd_h, cell_w, cell_h) =
            (yg.block_w, yg.block_h, yg.header_h, yg.wd_h,
             yg.cell_w, yg.cell_h);
        let ylog = format!(
            "px={} gy={} pw={} ph={} block_w={} block_h={} header_h={} wd_h={} cell_w={} cell_h={} month_w={} weekday_w={} day_w={} heading_nat={} caption_nat={} day_nat={} heading={} caption={} day={}",
            px, gy, pw, ph, block_w, block_h, header_h, wd_h,
            cell_w, cell_h, month_w, weekday_w, day_w,
            (m.heading_font_size * 10.0).round() as i32,
            (m.caption_font_size * 10.0).round() as i32,
            (m.small_font_size * 10.0).round() as i32,
            (yg.heading_font * 10.0).round() as i32,
            (yg.caption_font * 10.0).round() as i32,
            (yg.day_font * 10.0).round() as i32);
        if ylog != self.year_log {
            println!("CALENDAR_YEAR {}", ylog);
            self.year_log = ylog;
        }
        let today = markhor_appkit::now_local().date;
        // Today circle: filled pair (see draw_month).
        let (today_fill, today_ink) = t.colors.accent_pair();
        let year = self.selected.y;
        for month in 1..=12u32 {
            let bx = px + ((month - 1) % 4) as i32 * (block_w + gap);
            let by = gy + ((month - 1) / 4) as i32 * (block_h + gap);
            // Whole mini-month is a hit (later day hits win);
            // clicking it opens that month.
            self.hits.push(
                bx,
                by,
                block_w,
                block_h,
                &format!("year-month:{:04}-{:02}", year, month),
            );
            let is_current = year == today.y && month == today.m;
            markhor_render::draw_text_box_vcenter(
                ctx,
                bx as f64,
                by as f64,
                block_w as f64,
                header_h as f64,
                &m.font_family,
                yg.heading_font,
                markhor_render::Weight::Semibold,
                if is_current {
                    t.colors.c(&t.colors.accent)
                } else {
                    t.colors.c(&t.colors.text)
                },
                markhor_appkit::MONTHS[(month - 1) as usize],
                false,
            );
            for (i, d) in ["M", "T", "W", "T", "F", "S", "S"].iter().enumerate() {
                markhor_render::draw_text_box_vcenter(
                    ctx,
                    (bx + i as i32 * cell_w) as f64,
                    (by + header_h) as f64,
                    cell_w as f64,
                    wd_h as f64,
                    &m.font_family,
                    yg.caption_font,
                    markhor_render::Weight::Semibold,
                    t.colors.c(&t.colors.text_secondary),
                    d,
                    true,
                );
            }
            let lead = markhor_appkit::weekday(year, month, 1) as i32;
            let dim = markhor_appkit::days_in_month(year, month);
            for day in 1..=dim {
                let date = Date {
                    y: year,
                    m: month,
                    d: day,
                };
                let idx = lead + day as i32 - 1;
                let cx = bx + (idx % 7) * cell_w;
                let cy = by + header_h + wd_h + (idx / 7) * cell_h;
                let weekend = idx % 7 >= 5;
                if date == self.selected && date != today {
                    markhor_render::fill_rounded(
                        ctx,
                        (cx + 1) as f64,
                        (cy + 1) as f64,
                        (cell_w - 2) as f64,
                        (cell_h - 2) as f64,
                        m.radius_sm,
                        t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA),
                    );
                }
                if date == today {
                    ctx.new_path();
                    let r = (cell_h.min(cell_w) / 2 - 1).max(m.spacing_sm) as f64;
                    ctx.arc(
                        (cx + cell_w / 2) as f64,
                        (cy + cell_h / 2) as f64,
                        r,
                        0.0,
                        std::f64::consts::TAU,
                    );
                    markhor_render::set(ctx, today_fill);
                    let _ = ctx.fill();
                }
                markhor_render::draw_text_box_vcenter(
                    ctx,
                    cx as f64,
                    cy as f64,
                    cell_w as f64,
                    (cell_h - m.spacing_xs) as f64,
                    &m.font_family,
                    yg.day_font,
                    if date == today || date == self.selected {
                        markhor_render::Weight::Semibold
                    } else {
                        markhor_render::Weight::Normal
                    },
                    if date == today {
                        today_ink
                    } else if weekend {
                        t.colors.c(&t.colors.text_secondary)
                    } else {
                        t.colors.c(&t.colors.text)
                    },
                    &day.to_string(),
                    true,
                );
                // Event indicator: all-day = bar, timed = dot,
                // in the (first) event's calendar colour.
                let evs = self.day_events(date);
                if let Some(e) = evs.iter().find(|e| e.all_day) {
                    let bar_w = (cell_w * 3 / 5).max(m.spacing_md);
                    markhor_render::fill_rounded(
                        ctx,
                        (cx + (cell_w - bar_w) / 2) as f64,
                        (cy + cell_h - m.spacing_xs - 2) as f64,
                        bar_w as f64,
                        3.0,
                        m.radius_xs / 2.0,
                        self.cal_colour(&e.calendar),
                    );
                } else if let Some(e) = evs.first() {
                    ctx.new_path();
                    ctx.arc(
                        (cx + cell_w / 2) as f64,
                        (cy + cell_h - m.spacing_xs) as f64,
                        2.0,
                        0.0,
                        std::f64::consts::TAU,
                    );
                    markhor_render::set(ctx, self.cal_colour(&e.calendar));
                    let _ = ctx.fill();
                }
                self.hits.push(
                    cx,
                    cy,
                    cell_w,
                    cell_h,
                    &format!("year-day:{}", fmt_date(&date)),
                );
            }
        }
    }

    fn draw_editor(
        &mut self,
        ctx: &cairo::Context,
        w: i32,
        h: i32,
        m: &markhor_theme::Metrics,
        t: &markhor_theme::Theme,
    ) {
        let ed = self.editor.as_ref().unwrap();
        markhor_render::set(
            ctx,
            t.colors
                .c(&t.colors.shadow)
                .with_alpha(m.mc_dim_alpha + 0.15),
        );
        ctx.rectangle(0.0, 0.0, w as f64, h as f64);
        let _ = ctx.fill();
        // 2026-12-20 audit S13-104: the sheet was a fixed
        // 460x560 while its 11 rows grew with text, so
        // Cancel/Save painted over Calendar/Repeat/Reminder
        // at small heights and large text. Width grows with
        // text; height is the content's own, and the row
        // pitch (below) shrinks to the room that exists --
        // never below a field plus a gap.
        let delta = (m.font_size - 11.0).max(0.0) as i32;
        let dw = (460 + delta * 22).min(w - 24).max(200);
        let n_rows = if ed.all_day { 11 } else { 12 };
        let footer_h = m.button_height + 28;
        let need = 58 + n_rows * m.comfortable_row_height + footer_h;
        let dh = need.min(h - 24).max(200);
        let pitch = ((dh - 58 - footer_h) / n_rows.max(1))
            .clamp(m.field_height + 4, m.comfortable_row_height);
        let dx = (w - dw) / 2;
        let dy = (h - dh) / 2;
        markhor_render::fill_rounded(
            ctx,
            dx as f64,
            dy as f64,
            dw as f64,
            dh as f64,
            m.window_radius,
            t.colors.c(&t.colors.menu_background),
        );
        markhor_render::stroke_rounded(
            ctx,
            dx as f64,
            dy as f64,
            dw as f64,
            dh as f64,
            m.window_radius,
            t.colors.c(&t.colors.border),
            1.0,
        );
        markhor_render::draw_text(
            ctx,
            (dx + 22) as f64,
            (dy + 18) as f64,
            &m.font_family,
            m.font_size + 4.0,
            markhor_render::Weight::Bold,
            t.colors.c(&t.colors.text),
            if ed.id.is_some() {
                "Edit Event"
            } else {
                "New Event"
            },
        );
        // v0.0.175 measured label column (same class
        // as Contacts): fields sat at a fixed dx + 118
        // (96 px column) with labels unbounded, so at
        // font_size 17 "Repeat until" ran under the
        // field. Column = widest measured label +
        // spacing_md, floored at calendar_label_
        // column_min_width (96, default geometry
        // exact), clamped to keep form_field_min_
        // width of field; labels ellipsise into
        // label_max. CALENDAR_LABEL_COL logs it.
        let lx = dx + 22;
        let lc = markhor_appkit::form_label_column(
            ctx,
            &["Title", "Date", "End date", "Start", "End",
              "Location", "Invitees", "Notes", "Repeat until", "All-day",
              "Calendar", "Repeat", "Reminder"],
            dw - 44,
            m.calendar_label_column_min_width,
            m,
        );
        let llog = format!(
            "widest={} col={} label_max={} field_w={} dw={} font_size_x10={}",
            lc.widest, lc.col, lc.label_max, lc.field_w, dw,
            (m.font_size * 10.0).round() as i32);
        if llog != self.label_log {
            println!("CALENDAR_LABEL_COL {}", llog);
            self.label_log = llog;
        }
        let fx = lx + lc.col;
        let fw = lc.field_w;
        let mut y = dy + 58;
        // All-day replaces the Start/End time fields with an
        // End-date field (macOS editor shape).
        let mut rows: Vec<(&str, &Field, &str, usize)> = vec![
            ("Title", &ed.title, "Event title", 0),
            ("Date", &ed.date, "YYYY-MM-DD", 1),
        ];
        if ed.all_day {
            rows.push(("End date", &ed.end_date, "YYYY-MM-DD", 7));
        } else {
            rows.push(("Start", &ed.start, "HH:MM", 2));
            rows.push(("End", &ed.end, "HH:MM", 3));
        }
        rows.push(("Location", &ed.location, "Location", 4));
        rows.push(("Invitees", &ed.invitees, "Names or emails, comma-separated", 8));
        rows.push(("Notes", &ed.notes, "Notes", 5));
        rows.push(("Repeat until", &ed.until, "YYYY-MM-DD (optional)", 6));
        for (label, field, placeholder, idx) in rows {
            markhor_appkit::draw_form_label_side(ctx, lx as f64, y as f64,
                lc.label_max as f64, label, m, t);
            // Start/End share a row visually via narrower fields.
            // R182: date rows reserve the Pick… button inside.
            let width = if idx == 2 || idx == 3 { 110 }
                else if matches!(idx, 1 | 6 | 7) { pick_field_width(fw, m.spacing_sm) }
                else { fw };
            draw_field(
                ctx,
                &mut self.hits,
                fx,
                y,
                width,
                field,
                ed.focus == idx,
                placeholder,
                &format!("efield:{}", idx),
                m,
                t,
            );
            // r100fix1: date/time fields get a picker
            // button (typed entry still works).
            if matches!(idx, 1 | 2 | 3 | 6 | 7) {
                markhor_appkit::button(
                    ctx, &mut self.hits, fx + width + m.spacing_sm, y,
                    76, "Pick\u{2026}", false,
                    &format!("pick:{}", idx), m, t);
            }
            y += pitch;
            if idx == 1 {
                // All-day toggle (macOS switch) under the date.
                markhor_appkit::draw_form_label_side(ctx, lx as f64, y as f64,
                    lc.label_max as f64, "All-day", m, t);
                markhor_appkit::draw_switch(ctx, fx as f64, (y + 2) as f64,
                    if ed.all_day { 1.0 } else { 0.0 },
                    markhor_appkit::ControlState::default(), m, t);
                self.hits.push(lx, y, fx - lx + markhor_appkit::SWITCH_W, 28, "etoggle:allday");
                y += pitch;
            }
        }
        // Cycle buttons: calendar / repeat / reminder.
        let cal_name = self
            .calendars
            .iter()
            .find(|c| c.id == ed.calendar)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| ed.calendar.clone());
        markhor_render::draw_text_box_vcenter(
            ctx,
            lx as f64,
            y as f64,
            lc.label_max as f64,
            28.0,
            &m.font_family,
            m.font_size,
            markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary),
            "Calendar",
            false,
        );
        ctx.new_path();
        ctx.arc(
            (fx + 10) as f64,
            (y + 14) as f64,
            6.0,
            0.0,
            std::f64::consts::TAU,
        );
        markhor_render::set(ctx, self.cal_colour(&ed.calendar));
        let _ = ctx.fill();
        markhor_appkit::button(
            ctx,
            &mut self.hits,
            fx + 24,
            y + 1,
            (fw - 24).max(60),
            &cal_name,
            false,
            "ecycle:calendar",
            m,
            t,
        );
        stroke_btn(ctx, fx + 24, y + 1, (fw - 24).max(60), m, t);
        y += pitch;
        markhor_render::draw_text_box_vcenter(
            ctx,
            lx as f64,
            y as f64,
            lc.label_max as f64,
            28.0,
            &m.font_family,
            m.font_size,
            markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary),
            "Repeat",
            false,
        );
        let recur_label = markhor_appkit::fmt_repeat(&ed.recur, 1); // R286
        markhor_appkit::button(
            ctx,
            &mut self.hits,
            fx,
            y + 1,
            fw,
            &recur_label,
            false,
            "ecycle:recur",
            m,
            t,
        );
        stroke_btn(ctx, fx, y + 1, fw, m, t);
        y += pitch;
        markhor_render::draw_text_box_vcenter(
            ctx,
            lx as f64,
            y as f64,
            lc.label_max as f64,
            28.0,
            &m.font_family,
            m.font_size,
            markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary),
            "Reminder",
            false,
        );
        let rem_label = REMINDERS
            .iter()
            .find(|(v, _)| *v == ed.reminder_min)
            .map(|(_, l)| l.to_string())
            .unwrap_or_else(|| format!("{} before", markhor_core::count_noun(ed.reminder_min.max(0) as u64, "minute", "minutes")));
        markhor_appkit::button(
            ctx,
            &mut self.hits,
            fx,
            y + 1,
            fw,
            &rem_label,
            false,
            "ecycle:reminder",
            m,
            t,
        );
        stroke_btn(ctx, fx, y + 1, fw, m, t);
        let by = dy + dh - m.button_height - 16;
        let pair = markhor_appkit::dialog_button_widths(ctx, &["Cancel", "Save"], m);
        let (cancel_w, save_w) = (pair[0], pair[1]);
        let delete_w = markhor_appkit::dialog_button_widths(ctx, &["Delete"], m)[0];
        if ed.id.is_some() {
            markhor_appkit::button(
                ctx,
                &mut self.hits,
                dx + 22,
                by,
                delete_w,
                "Delete",
                false,
                "edelete",
                m,
                t,
            );
        }
        markhor_appkit::button(
            ctx,
            &mut self.hits,
            dx + dw - 22 - save_w - m.spacing_sm - cancel_w,
            by,
            cancel_w,
            "Cancel",
            false,
            "ecancel",
            m,
            t,
        );
        stroke_btn(ctx, dx + dw - 22 - save_w - m.spacing_sm - cancel_w, by, cancel_w, m, t);
        markhor_appkit::button(
            ctx,
            &mut self.hits,
            dx + dw - 22 - save_w,
            by,
            save_w,
            "Save",
            true,
            "ecommit",
            m,
            t,
        );
    }
}

impl Cal {
    fn menubar(&self) -> markhor_appkit::appmenu::Menus {
        vec![
            (
                "File".into(),
                vec![
                    ("New Event".into(), "new".into()),
                    ("New Calendar".into(), "cal:new".into()),
                    ("-".into(), "".into()),
                    ("Import .ics".into(), "import".into()),
                    ("Export .ics".into(), "export".into()),
                    ("-".into(), "".into()),
                    ("Delete Event".into(), "delete-selected".into()),
                ],
            ),
            (
                "Edit".into(),
                vec![
                    ("Undo".into(), "edit:undo".into()),
                    ("Redo".into(), "edit:redo".into()),
                    ("-".into(), "".into()),
                    ("Cut".into(), "edit:cut".into()),
                    ("Copy".into(), "edit:copy".into()),
                    ("Paste".into(), "edit:paste".into()),
                    ("Select All".into(), "edit:select-all".into()),
                    ("-".into(), "".into()),
                    ("Find".into(), "find".into()),
                ],
            ),
            (
                "View".into(),
                vec![
                    ("Day".into(), "view:day".into()),
                    ("Week".into(), "view:week".into()),
                    ("Month".into(), "view:month".into()),
                    ("Year".into(), "view:year".into()),
                    ("-".into(), "".into()),
                    ("Today".into(), "today".into()),
                    ("Previous".into(), "prev".into()),
                    ("Next".into(), "next".into()),
                ],
            ),
            (
                "Help".into(),
                vec![("About Calendar".into(), "about".into())],
            ),
        ]
    }

    fn focused_edit(&mut self, action: &str) {
        if let Some(ed) = &mut self.editor {
            let i = ed.focus;
            let clip = &self.clip;
            let conn = &self.conn;
            ed.field_mut(i).edit_action(action, clip, conn);
        } else if self.search_focus {
            self.query.edit_action(action, &self.clip, &self.conn);
        }
    }

    fn dialog_ok(&mut self) {
        let Some(dlg) = self.dialog.take() else {
            return;
        };
        let value = dlg
            .field
            .as_ref()
            .map(|f| f.text.trim().to_string())
            .unwrap_or_default();
        match dlg.kind.as_str() {
            "cal:new" => {
                if value.is_empty() {
                    self.status = "Calendar needs a name".into();
                } else {
                    let mut id = common::slug(&value);
                    let mut n = 2;
                    while self.calendars.iter().any(|c| c.id == id) {
                        id = format!("{}-{}", common::slug(&value), n);
                        n += 1;
                    }
                    let colour = SWATCHES[self.calendars.len() % SWATCHES.len()]
                        .0
                        .to_string();
                    self.calendars.push(CalList {
                        id,
                        name: value.clone(),
                        colour,
                        visible: true,
                    });
                    self.save();
                    // v0.0.170: the new calendar lands at
                    // the end, possibly past the fold.
                    self.reveal_cal(self.calendars.len() - 1);
                    self.status = format!("Calendar {} created", value);
                    println!("CALENDAR_CAL_NEW name={}", value);
                }
            }
            "cal:rename" => {
                if let Some(id) = self.menu_cal.clone() {
                    if !value.is_empty() {
                        if let Some(c) = self.calendars.iter_mut().find(|c| c.id == id) {
                            c.name = value;
                        }
                        self.save();
                        self.status = "Calendar renamed".into();
                    }
                }
            }
            "cal:delete" => {
                if let Some(id) = self.menu_cal.clone() {
                    if self.calendars.len() <= 1 {
                        self.status = "Keep at least one calendar".into();
                    } else {
                        self.calendars.retain(|c| c.id != id);
                        let fallback = self.calendars[0].id.clone();
                        for e in self.events.iter_mut() {
                            if e.calendar == id {
                                e.calendar = fallback.clone();
                            }
                        }
                        self.save();
                        self.status = "Calendar deleted; its events moved".into();
                        println!("CALENDAR_CAL_DELETE id={}", id);
                    }
                }
            }
            _ => {}
        }
        self.draw();
    }

    fn ics_path() -> std::path::PathBuf {
        markhor_core::home_dir().join("markhor-calendar.ics")
    }

    fn act(&mut self, action: &str) {
        if self.dialog.is_some() {
            match action {
                "dlg:ok" => self.dialog_ok(),
                "dlg:cancel" => {
                    self.dialog = None;
                    self.draw();
                }
                _ => {}
            }
            return;
        }
        if let Some(idx) = action.strip_prefix("pick:")
            .and_then(|v| v.parse::<usize>().ok())
        {
            if let Some(ed) = &self.editor {
                let text = match idx {
                    1 => ed.date.text.clone(),
                    2 => ed.start.text.clone(),
                    3 => ed.end.text.clone(),
                    6 => ed.until.text.clone(),
                    _ => ed.end_date.text.clone(),
                };
                let picker = if matches!(idx, 2 | 3) {
                    let (hh, mi) = markhor_appkit::parse_hhmm(&text)
                        .unwrap_or((9, 0));
                    markhor_appkit::Picker::time(
                        if idx == 2 { "Start time" } else { "End time" },
                        hh, mi)
                } else {
                    markhor_appkit::Picker::date(
                        match idx {
                            1 => "Event date",
                            6 => "Repeat until",
                            _ => "End date",
                        },
                        markhor_appkit::parse_iso_date(&text),
                        idx == 6)
                };
                println!("CALENDAR_PICKER field={} {}",
                    idx, picker.log_line(self.w, self.h,
                                         &self.theme.metrics));
                self.picker = Some((picker, idx));
            }
            self.draw();
            return;
        }
        match action {
            "about" => {
                markhor_core::apps::launch(&[
                    "markhor-settings".into(),
                    "--about-app".into(),
                    "markhor-calendar".into(),
                ]);
                return;
            }
            "new" => self.open_editor_new(self.selected),
            "today" => {
                self.selected = markhor_appkit::now_local().date;
            }
            "prev" => self.shift_view(-1),
            "next" => self.shift_view(1),
            "view:day" => self.set_view(View::Day),
            "view:week" => self.set_view(View::Week),
            "view:month" => self.set_view(View::Month),
            "view:year" => self.set_view(View::Year),
            "etoggle:allday" => {
                if let Some(ed) = &mut self.editor {
                    ed.all_day = !ed.all_day;
                    if ed.all_day {
                        if ed.end_date.text.trim().is_empty() {
                            ed.end_date.set(&ed.date.text.clone());
                        }
                        if ed.focus == 2 || ed.focus == 3 {
                            ed.focus = 7;
                        }
                    } else if ed.focus == 7 {
                        ed.focus = 2;
                    }
                    println!("CALENDAR_ALLDAY_TOGGLE all_day={}", ed.all_day);
                }
            }
            "field:search:clear" => {
                self.query.text.clear();
                self.query.cursor = 0;
                self.query.anchor = None;
                self.search_focus = true;
            }
            "find" | "field:search" => {
                self.search_focus = true;
                if action == "find" {
                    self.query.select_all();
                }
            }
            "cal:new" => {
                self.dialog = Some(Dialog::prompt(
                    "New Calendar",
                    "Calendar name:",
                    "",
                    "cal:new",
                ));
            }
            "ecommit" => self.commit_editor(),
            "ecancel" => self.editor = None,
            "edelete" => {
                if let Some(id) = self.editor.as_ref().and_then(|e| e.id.clone()) {
                    self.delete_event(&id);
                }
            }
            "delete-selected" => {
                if let Some((id, _)) = self.menu_event.clone() {
                    self.delete_event(&id);
                } else if let Some(id) = self.editor.as_ref().and_then(|e| e.id.clone()) {
                    self.delete_event(&id);
                } else {
                    self.status = "Select an event first".into();
                }
            }
            "ecycle:calendar" => {
                if let Some(ed) = &mut self.editor {
                    let pos = self
                        .calendars
                        .iter()
                        .position(|c| c.id == ed.calendar)
                        .unwrap_or(0);
                    if !self.calendars.is_empty() {
                        ed.calendar = self.calendars[(pos + 1) % self.calendars.len()].id.clone();
                    }
                }
            }
            "ecycle:recur" => {
                if let Some(ed) = &mut self.editor {
                    let pos = RECURS.iter().position(|r| *r == ed.recur).unwrap_or(0);
                    ed.recur = RECURS[(pos + 1) % RECURS.len()].to_string();
                }
            }
            "ecycle:reminder" => {
                if let Some(ed) = &mut self.editor {
                    let pos = REMINDERS
                        .iter()
                        .position(|(v, _)| *v == ed.reminder_min)
                        .unwrap_or(0);
                    ed.reminder_min = REMINDERS[(pos + 1) % REMINDERS.len()].0;
                }
            }
            "export" => {
                let path = Self::ics_path();
                match markhor_core::write_atomic(&path, &export_ics(&self.calendars, &self.events)) {
                    Ok(_) => {
                        self.status = format!(
                            "Exported {} to {}",
                            markhor_core::count_noun(self.events.len(), "event", "events"),
                            path.display()
                        );
                        println!(
                            "CALENDAR_EXPORT events={} all_day={}",
                            self.events.len(),
                            self.events.iter().filter(|e| e.all_day).count()
                        );
                    }
                    Err(e) => self.status = format!("Export failed: {}", e),
                }
            }
            "import" => {
                let path = Self::ics_path();
                match std::fs::read_to_string(&path) {
                    Ok(text) => {
                        let imported = import_ics(&text, &mut self.calendars);
                        let mut added = 0;
                        for e in imported {
                            if !self.events.iter().any(|x| x.id == e.id) {
                                self.events.push(e);
                                added += 1;
                            }
                        }
                        self.events.sort_by_key(|e| (e.date, e.start));
                        self.save();
                        self.status = format!("Imported {} from {}", markhor_core::count_noun(added, "event", "events"), markhor_core::display_path(&path));
                        println!(
                            "CALENDAR_IMPORT added={} all_day={}",
                            added,
                            self.events.iter().filter(|e| e.all_day).count()
                        );
                    }
                    Err(e) => self.status = format!("Import failed: {} ({})", e, path.display()),
                }
            }
            _ => {
                if let Some(rest) = action.strip_prefix("event:") {
                    if let Some((id, date)) = rest.rsplit_once(':') {
                        let occ = parse_date(date).unwrap_or(self.selected);
                        self.menu_event = Some((id.to_string(), occ));
                        println!("CALENDAR_EVENT_OPEN id={} date={}", id, fmt_date(&occ));
                        self.open_editor(id, occ);
                    }
                } else if let Some(d) = action.strip_prefix("year-day:") {
                    if let Some(date) = parse_date(d) {
                        self.selected = date;
                        self.set_view(View::Day);
                    }
                } else if let Some(ym) = action.strip_prefix("year-month:") {
                    if let Some(date) = parse_date(&format!("{}-01", ym)) {
                        let day = self
                            .selected
                            .d
                            .min(markhor_appkit::days_in_month(date.y, date.m));
                        self.selected = Date { d: day, ..date };
                        self.set_view(View::Month);
                    }
                } else if let Some(d) = action.strip_prefix("day:") {
                    if let Some(date) = parse_date(d) {
                        self.selected = date;
                    }
                } else if let Some(id) = action.strip_prefix("cal-toggle:") {
                    self.reveal_cal_id(id);
                    if let Some(c) = self.calendars.iter_mut().find(|c| c.id == id) {
                        c.visible = !c.visible;
                        println!("CALENDAR_CAL_TOGGLE id={} visible={}", c.id, c.visible);
                    }
                    self.save();
                } else if let Some(id) = action.strip_prefix("cal:") {
                    self.reveal_cal_id(id);
                    self.menu_cal = Some(id.to_string());
                    self.status = "Right-click a calendar to rename, recolour or delete it".into();
                } else if let Some(i) = action.strip_prefix("efield:") {
                    if let (Some(ed), Ok(i)) = (&mut self.editor, i.parse::<usize>()) {
                        ed.focus = i;
                    }
                } else if action.starts_with("edit:") {
                    self.focused_edit(action);
                }
            }
        }
        self.draw();
    }

    // ---- context menus ----

    fn open_event_menu(&mut self, id: &str, date: Date, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        self.menu_event = Some((id.to_string(), date));
        self.menu.open(
            &self.conn,
            x,
            y,
            vec![
                MenuItem::new("Edit Event", "ctx:event-edit"),
                MenuItem::new("Duplicate", "ctx:event-duplicate"),
                MenuItem::new("Copy Title", "ctx:event-copy"),
                MenuItem::separator(),
                MenuItem::new("Delete Event", "ctx:event-delete"),
            ],
        );
        println!("CALENDAR_MENU kind=event id={}", id);
    }

    fn open_day_menu(&mut self, date: Date, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        self.menu_day = Some(date);
        self.menu.open(
            &self.conn,
            x,
            y,
            vec![
                MenuItem::new(&format!("New Event on {}", fmt_date(&date)), "ctx:day-new"),
                MenuItem::new("Go to Day", "ctx:day-goto"),
            ],
        );
        println!("CALENDAR_MENU kind=day date={}", fmt_date(&date));
    }

    fn open_cal_menu(&mut self, id: &str, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        let Some(cal) = self.calendars.iter().find(|c| c.id == id).cloned() else {
            return;
        };
        self.menu_cal = Some(id.to_string());
        let colours: Vec<MenuItem> = SWATCHES
            .iter()
            .map(|(name, _)| {
                MenuItem::checked(
                    name,
                    &format!("ctx:cal-colour:{}", name),
                    *name == cal.colour,
                )
            })
            .collect();
        self.menu.open(
            &self.conn,
            x,
            y,
            vec![
                MenuItem::new(
                    if cal.visible {
                        "Hide Calendar"
                    } else {
                        "Show Calendar"
                    },
                    "ctx:cal-toggle",
                ),
                MenuItem::new("Rename Calendar", "ctx:cal-rename"),
                MenuItem::submenu("Colour", colours),
                MenuItem::separator(),
                MenuItem::new("Delete Calendar", "ctx:cal-delete"),
            ],
        );
        println!("CALENDAR_MENU kind=calendar id={}", id);
    }

    fn menu_action(&mut self, action: &str) {
        match action {
            "ctx:event-edit" => {
                if let Some((id, date)) = self.menu_event.clone() {
                    self.open_editor(&id, date);
                }
            }
            "ctx:event-duplicate" => {
                if let Some((id, _)) = self.menu_event.clone() {
                    self.duplicate_event(&id);
                }
            }
            "ctx:event-copy" => {
                if let Some((id, _)) = self.menu_event.clone() {
                    if let Some(e) = self.events.iter().find(|e| e.id == id) {
                        self.clip.set_text(&self.conn, &e.title);
                        self.status = "Title copied".into();
                    }
                }
            }
            "ctx:event-delete" => {
                if let Some((id, _)) = self.menu_event.clone() {
                    self.delete_event(&id);
                }
            }
            "ctx:day-new" => {
                if let Some(date) = self.menu_day {
                    self.selected = date;
                    self.open_editor_new(date);
                }
            }
            "ctx:day-goto" => {
                if let Some(date) = self.menu_day {
                    self.selected = date;
                    self.set_view(View::Day);
                }
            }
            "ctx:cal-toggle" => {
                if let Some(id) = self.menu_cal.clone() {
                    self.act(&format!("cal-toggle:{}", id));
                    return;
                }
            }
            "ctx:cal-rename" => {
                let name = self
                    .menu_cal
                    .as_ref()
                    .and_then(|id| self.calendars.iter().find(|c| &c.id == id))
                    .map(|c| c.name.clone())
                    .unwrap_or_default();
                self.dialog = Some(Dialog::prompt(
                    "Rename Calendar",
                    "Calendar name:",
                    &name,
                    "cal:rename",
                ));
            }
            "ctx:cal-delete" => {
                let name = self
                    .menu_cal
                    .as_ref()
                    .and_then(|id| self.calendars.iter().find(|c| &c.id == id))
                    .map(|c| c.name.clone())
                    .unwrap_or_default();
                self.dialog = Some(Dialog::confirm(
                    "Delete Calendar?",
                    &format!(
                        "\"{}\" will be deleted. Its events move to another calendar.",
                        name
                    ),
                    "cal:delete",
                    "Delete",
                ));
            }
            _ => {
                if let Some(colour) = action.strip_prefix("ctx:cal-colour:") {
                    if let Some(id) = self.menu_cal.clone() {
                        if let Some(c) = self.calendars.iter_mut().find(|c| c.id == id) {
                            c.colour = colour.to_string();
                        }
                        self.save();
                        println!("CALENDAR_CAL_COLOUR id={} colour={}", id, colour);
                    }
                } else {
                    self.act(action);
                    return;
                }
            }
        }
        self.draw();
    }

    fn picker_outcome(&mut self,
                      outcome: Option<markhor_appkit::PickerOutcome>) {
        use markhor_appkit::PickerOutcome as O;
        match outcome {
            Some(O::Date(y, mo, d)) => {
                if let (Some((_, idx)), Some(ed)) =
                    (self.picker.take(), &mut self.editor)
                {
                    ed.field_mut(idx).set(&format!(
                        "{:04}-{:02}-{:02}", y, mo, d));
                    println!("CALENDAR_PICKED field={} {:04}-{:02}-{:02}",
                             idx, y, mo, d);
                }
            }
            Some(O::Time(hh, mi)) => {
                if let (Some((_, idx)), Some(ed)) =
                    (self.picker.take(), &mut self.editor)
                {
                    ed.field_mut(idx).set(&format!("{:02}:{:02}", hh, mi));
                    println!("CALENDAR_PICKED field={} {:02}:{:02}",
                             idx, hh, mi);
                }
            }
            Some(O::Clear) => {
                if let (Some((_, idx)), Some(ed)) =
                    (self.picker.take(), &mut self.editor)
                {
                    ed.field_mut(idx).set("");
                }
            }
            Some(O::Cancelled) => {
                self.picker = None;
            }
            None => {}
        }
        self.draw();
    }

    fn key(&mut self, detail: u8, state: u16) {
        if self.picker.is_some() {
            if let Some(key) = decode_key(detail, state) {
                let outcome = self.picker.as_mut()
                    .and_then(|(p, _)| p.key(&key));
                self.picker_outcome(outcome);
            }
            return;
        }
        // v0.0.170: PageUp/PageDown page the calendars
        // list by one viewport. They had no meaning in
        // Calendar before (decode_key does not map
        // them); Left/Right keep their view-shift
        // meaning and dialog/editor/search own keys
        // first.
        if self.dialog.is_none() && self.editor.is_none() && !self.search_focus
            && (detail == 112 || detail == 117) {
            let page = self.cal_geom_now().page;
            self.cal_scroll_by(if detail == 117 { page } else { -page });
            self.draw();
            return;
        }
        // v0.0.20 Tab traversal across appkit controls.
        // Search owns its keys while focused (2026-12-20
        // audit class: Space/Tab must not activate or
        // cycle stale controls mid-query).
        if self.dialog.is_none() && self.editor.is_none() && !self.search_focus {
            if let Some(fk) = self.tracker.focus_key(&self.hits, detail, state) {
                match fk {
                    markhor_appkit::FocusKey::Moved(a, kind) => {
                        println!("FOCUS app=calendar action={}", a);
                        if kind == markhor_appkit::HitKind::TextField { self.act(&a); } else { self.search_focus = false; self.draw(); }
                    }
                    markhor_appkit::FocusKey::Activate(a) => {
                        println!("CONTROL_ACTIVATE app=calendar action={}", a);
                        self.act(&a);
                    }
                }
                return;
            }
        }
        let Some(key) = decode_key(detail, state) else {
            return;
        };
        if self.dialog.is_some() {
            match key {
                Key::Enter => self.dialog_ok(),
                Key::Escape => {
                    self.dialog = None;
                    self.draw();
                }
                _ => {
                    if let Some(letter) = shortcut_letter(state, &key) {
                        if let Some(dlg) = &mut self.dialog {
                            if let Some(f) = &mut dlg.field {
                                f.edit_action(&edit_name(letter, state), &self.clip, &self.conn);
                            }
                        }
                    } else if let Some(dlg) = &mut self.dialog {
                        if let Some(f) = &mut dlg.field {
                            f.key(&key, common::shift_held(state));
                        }
                    }
                    self.draw();
                }
            }
            return;
        }
        if let Some(letter) = shortcut_letter(state, &key) {
            match letter {
                'n' => self.act("new"),
                't' => self.act("today"),
                'f' => self.act("find"),
                'x' | 'c' | 'v' | 'a' | 'z' => {
                    self.focused_edit(&edit_name(letter, state));
                    self.draw();
                }
                _ => {}
            }
            return;
        }
        // Cmd/Ctrl+1/2/3/4 = Day/Week/Month/Year (macOS).
        if state & (4 | 64) != 0 {
            match key {
                Key::Char('1') => return self.act("view:day"),
                Key::Char('2') => return self.act("view:week"),
                Key::Char('3') => return self.act("view:month"),
                Key::Char('4') => return self.act("view:year"),
                Key::Delete => return self.act("delete-selected"),
                _ => {}
            }
        }
        if self.editor.is_some() {
            match key {
                Key::Enter => {
                    self.commit_editor();
                    self.draw();
                }
                Key::Escape => {
                    self.editor = None;
                    self.draw();
                }
                Key::Tab => {
                    if let Some(ed) = &mut self.editor {
                        // Skip time fields when all-day, and the
                        // end-date field when timed.
                        loop {
                            ed.focus = (ed.focus + 1) % 9;
                            let hidden = if ed.all_day {
                                ed.focus == 2 || ed.focus == 3
                            } else {
                                ed.focus == 7
                            };
                            if !hidden {
                                break;
                            }
                        }
                    }
                    self.draw();
                }
                _ => {
                    if let Some(ed) = &mut self.editor {
                        let i = ed.focus;
                        // Single-line fields: Enter handled above.
                        if key != Key::Enter {
                            ed.field_mut(i).key(&key, common::shift_held(state));
                        }
                    }
                    self.draw();
                }
            }
            return;
        }
        if self.search_focus {
            match key {
                Key::Escape => {
                    self.query.set("");
                    self.search_focus = false;
                }
                Key::Tab => {}
                Key::Enter => {
                    if let Some((e, occ)) = self.search_results().first().cloned() {
                        self.selected = occ;
                        self.open_editor(&e.id, occ);
                    }
                }
                _ => {
                    self.query.key(&key, common::shift_held(state));
                }
            }
            self.draw();
            return;
        }
        match key {
            Key::Left => {
                self.shift_view(-1);
                self.draw();
            }
            Key::Right => {
                self.shift_view(1);
                self.draw();
            }
            _ => {}
        }
    }
}

fn stroke_btn(ctx: &cairo::Context, x: i32, y: i32, w: i32, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
    markhor_render::stroke_rounded(
        ctx,
        x as f64,
        y as f64,
        w as f64,
        26.0,
        m.control_radius,
        t.colors.c(&t.colors.border).with_alpha(0.9),
        1.0,
    );
}

fn edit_name(letter: char, state: u16) -> String {
    format!(
        "edit:{}",
        match letter {
            'x' => "cut",
            'c' => "copy",
            'v' => "paste",
            'a' => "select-all",
            'z' =>
                if common::shift_held(state) {
                    "redo"
                } else {
                    "undo"
                },
            _ => "copy",
        }
    )
}


/// 2026-12-20 audit S13-104: at 520x380 (and 640x420) with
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
    markhor_appkit::scaled_window_min(f, (760, 1020), (520, 640))
}

fn window_size() -> markhor_appkit::WindowSize {
    let (mw, mh) = window_min();
    markhor_appkit::WindowSize::new(mw, mh)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 2 && args[1] == "--list" {
        let (_, events) = load_store();
        for e in &events {
            println!(
                "CALENDAR_EVENT id={} title={} date={} end_date={} all_day={} start={} end={} calendar={} recur={}",
                e.id,
                e.title,
                fmt_date(&e.date),
                e.end_date.map(|d| fmt_date(&d)).unwrap_or_default(),
                e.all_day,
                fmt_time(e.start.0, e.start.1),
                fmt_time(e.end.0, e.end.1),
                e.calendar,
                e.recur
            );
        }
        println!(
            "CALENDAR_LIST events={} all_day={}",
            events.len(),
            events.iter().filter(|e| e.all_day).count()
        );
        return;
    }
    if args.len() == 3 && args[1] == "--export" {
        let (calendars, events) = load_store();
        match markhor_core::write_atomic(std::path::Path::new(&args[2]), &export_ics(&calendars, &events)) {
            Ok(_) => println!(
                "CALENDAR_EXPORT_OK events={} all_day={}",
                events.len(),
                events.iter().filter(|e| e.all_day).count()
            ),
            Err(e) => println!("CALENDAR_EXPORT_ERROR {}", e),
        }
        return;
    }
    if args.len() == 3 && args[1] == "--import" {
        match std::fs::read_to_string(&args[2]) {
            Ok(text) => {
                let (mut calendars, mut events) = load_store();
                let imported = import_ics(&text, &mut calendars);
                let mut added = 0;
                let mut added_all_day = 0;
                for e in imported {
                    if !events.iter().any(|x| x.id == e.id) {
                        if e.all_day {
                            added_all_day += 1;
                        }
                        events.push(e);
                        added += 1;
                    }
                }
                events.sort_by_key(|e| (e.date, e.start));
                save_store(&calendars, &events);
                println!(
                    "CALENDAR_IMPORT_OK added={} all_day={}",
                    added, added_all_day
                );
            }
            Err(e) => println!("CALENDAR_IMPORT_ERROR {}", e),
        }
        return;
    }
    if args.len() == 2 && args[1] == "--check" {
        let (calendars, mut events) = load_store();
        let fired = fire_reminders(&calendars, &mut events);
        println!("CALENDAR_CHECK fired={}", fired);
        return;
    }
    if args.len() == 5 && args[1] == "--occurrences" {
        let (_, events) = load_store();
        let substr = args[2].to_lowercase();
        let from = parse_date(&args[3]).unwrap_or_else(|| markhor_appkit::now_local().date);
        let count: usize = args[4].parse().unwrap_or(3);
        match events
            .iter()
            .find(|e| e.title.to_lowercase().contains(&substr))
        {
            Some(e) => {
                let mut dates = Vec::new();
                let mut cursor = from;
                for _ in 0..count {
                    match next_occurrence(e, cursor) {
                        Some(d) => {
                            dates.push(fmt_date(&d));
                            cursor = add_days(d, 1);
                        }
                        None => break,
                    }
                }
                println!(
                    "CALENDAR_OCCURRENCES title={} dates={} all_day={} end_date={}",
                    e.title,
                    dates.join(","),
                    e.all_day,
                    e.end_date.map(|d| fmt_date(&d)).unwrap_or_default()
                );
            }
            None => println!("CALENDAR_OCCURRENCES none"),
        }
        return;
    }

    let (conn, win, w, h) = markhor_appkit::open_window_sized(
        "markhor-calendar",
        "Calendar",
        "MARKHOR_CALENDAR_GEOMETRY",
        (90, 60, 1040, 650),
        window_size(),
    );
    let theme = LiveTheme::new();
    let (menu, clip) = markhor_appkit::menu_and_clipboard(&conn);
    let (calendars, events) = load_store();
    let now = markhor_appkit::now_local().date;
    let mut app = Cal {
        icons: markhor_render::IconCache::new(&theme.theme.icon_theme.clone()),
        conn,
        win,
        w,
        h,
        theme,
        hits: Hits::default(),
        tracker: markhor_appkit::HoverTracker::new(),
        calendars,
        events,
        view: View::Month,
        selected: now,
        query: Field::default(),
        search_focus: false,
        editor: None,
        status: String::new(),
        menu,
        clip,
        menu_event: None,
        menu_day: None,
        menu_cal: None,
        dialog: None,
        picker: None,
        last_check: std::time::Instant::now(),
        scene: markhor_render::scene::Scene::new(),
        hits_painted: false,
        day_scroll: 0,
        day_sb_drag: None,
        day_pane: (0, 0, 0, 0),
        day_max: 0,
        day_scroll_for: None,
        last_day_scroll: std::time::Instant::now(),
        search_scroll: 0,
        search_sb_drag: None,
        search_pane: (0, 0, 0, 0),
        search_max: 0,
        search_scroll_for: None,
        last_search_scroll: std::time::Instant::now(),
        week_scroll: 0,
        week_sb_drag: None,
        week_pane: (0, 0, 0, 0),
        week_max: 0,
        week_scroll_for: None,
        last_week_scroll: std::time::Instant::now(),
        cal_scroll: 0,
        cal_sb_drag: None,
        last_cal_scroll: std::time::Instant::now(),
        cal_log: String::new(),
        label_log: String::new(),
        header_log: String::new(),
        year_log: String::new(),
        footer_cache: None,
        footer_log: String::new(),
        month_log: String::new(),
        week_log: String::new(),
        day_log: String::new(),
        search_log: String::new(),
    };
    app.draw();
    // Flush the first present before READY: READY used to
    // print with the frame still in the socket buffer.
    let _ = app.conn.flush();
    markhor_appkit::appmenu::publish(&app.conn, app.win, &app.menubar());
    println!(
        "CALENDAR_READY events={} calendars={}",
        app.events.len(),
        app.calendars.len()
    );
    markhor_core::log("markhor-calendar", "CALENDAR_READY");
    // Startup re-present (2027-01-02 sweep: in a live
    // session the window sat blank surface-colour with no
    // titlebar content at 3 s despite CALENDAR_READY, while
    // standalone it paints fine). The first present can race
    // the WM framing/redirecting the window: those pixels
    // never reach the framed window, and because Calendar
    // is otherwise static (no spinner/caret redraw) nothing
    // ever repaints — the retained scene diff also sees an
    // unchanged frame and presents 0. Force a full
    // re-present twice shortly after startup, and on any
    // map/reparent/configure inside the startup window, so
    // the framed window provably holds the calendar.
    let started = std::time::Instant::now();
    let mut startup_repaints = 0u8;
    loop {
        if startup_repaints < 2
            && started.elapsed() >= std::time::Duration::from_millis(if startup_repaints == 0 { 250 } else { 1200 })
        {
            startup_repaints += 1;
            app.scene.invalidate_present();
            app.draw();
            let _ = app.conn.flush();
            println!("CALENDAR_REPRESENT stage={}", startup_repaints);
        }
        if app.theme.poll() {
            { let (mw, mh) = window_min();
              markhor_appkit::set_size_hints(&app.conn, app.win, window_size());
              if app.w < mw || app.h < mh { let _ = app.conn.configure_window(app.win, &x11rb::protocol::xproto::ConfigureWindowAux::new().width(app.w.max(mw) as u32).height(app.h.max(mh) as u32)); } }
            app.icons.set_theme(&app.theme.theme.icon_theme.clone());
            app.draw();
        }
        if app.last_check.elapsed().as_secs() >= 20 {
            app.last_check = std::time::Instant::now();
            let fired = fire_reminders(&app.calendars.clone(), &mut app.events);
            if fired > 0 {
                app.status = format!("{} event reminder(s) sent", fired);
                app.draw();
            }
        }
        if app.theme.metrics.scrollbar_visibility == "when-scrolling"
            && app.view == View::Day && app.day_max > 0
            && app.day_sb_drag.is_none()
            && app.last_day_scroll.elapsed().as_millis() >= 1200
            && app.last_day_scroll.elapsed().as_millis() < 1500
        {
            app.draw(); // Day bar fades out
        }
        if app.theme.metrics.scrollbar_visibility == "when-scrolling"
            && !app.query.text.is_empty() && app.search_max > 0
            && app.search_sb_drag.is_none()
            && app.last_search_scroll.elapsed().as_millis() >= 1200
            && app.last_search_scroll.elapsed().as_millis() < 1500
        {
            app.draw(); // Search bar fades out
        }
        if app.theme.metrics.scrollbar_visibility == "when-scrolling"
            && app.view == View::Week && app.query.text.is_empty()
            && app.week_max > 0
            && app.week_sb_drag.is_none()
            && app.last_week_scroll.elapsed().as_millis() >= 1200
            && app.last_week_scroll.elapsed().as_millis() < 1500
        {
            app.draw(); // Week bar fades out
        }
        if app.theme.metrics.scrollbar_visibility == "when-scrolling"
            && app.cal_geom_now().max_off > 0
            && app.cal_sb_drag.is_none()
            && app.last_cal_scroll.elapsed().as_millis() >= 1200
            && app.last_cal_scroll.elapsed().as_millis() < 1500
        {
            app.draw(); // Calendars bar fades out
        }
        let Some(event) = markhor_appkit::poll_event(&app.conn) else {
            continue;
        };
        app.clip.handle_event(&app.conn, &event);
        if app.menu.is_open() {
            match app.menu.handle_event(&app.conn, &event) {
                markhor_appkit::menu::Outcome::Action(a) => {
                    app.menu_action(&a);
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
        let menubar = app.menubar();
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
                    } else if started.elapsed() < std::time::Duration::from_secs(3) {
                        // Same-size configure during startup =
                        // the WM placing/framing us; pixels
                        // presented before that may be gone.
                        app.scene.invalidate_present();
                        app.draw();
                    }
                }
            }
            Event::MapNotify(e) if e.window == app.win => {
                if started.elapsed() < std::time::Duration::from_secs(3) {
                    app.scene.invalidate_present();
                    app.draw();
                }
            }
            Event::ReparentNotify(e) if e.window == app.win => {
                if started.elapsed() < std::time::Duration::from_secs(3) {
                    app.scene.invalidate_present();
                    app.draw();
                }
            }
            Event::MotionNotify(e) => {
                app.tracker.pointer = Some((e.event_x as i32, e.event_y as i32));
                if let Some((grab, ty, th, thumb_h, max_off)) = app.day_sb_drag {
                    // v0.0.104 Day thumb drag: 1:1 along
                    // the travel, grab preserved.
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, ty, th, thumb_h, max_off,
                    );
                    if next != app.day_scroll {
                        app.day_scroll = next;
                        app.last_day_scroll = std::time::Instant::now();
                        println!("CALENDAR_DAY_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                if let Some((grab, ty, th, thumb_h, max_off)) = app.search_sb_drag {
                    // v0.0.105 search thumb drag: 1:1
                    // along the travel, grab preserved.
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, ty, th, thumb_h, max_off,
                    );
                    if next != app.search_scroll {
                        app.search_scroll = next;
                        app.last_search_scroll = std::time::Instant::now();
                        println!("CALENDAR_SEARCH_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                if let Some((grab, ty, th, thumb_h, max_off)) = app.week_sb_drag {
                    // v0.0.106 Week thumb drag: 1:1
                    // along the travel, grab preserved.
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, ty, th, thumb_h, max_off,
                    );
                    if next != app.week_scroll {
                        app.week_scroll = next;
                        app.last_week_scroll = std::time::Instant::now();
                        println!("CALENDAR_WEEK_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                if let Some((grab, ty, th, thumb_h, max_off)) = app.cal_sb_drag {
                    // v0.0.170 calendars thumb drag: 1:1
                    // along the travel, grab preserved.
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, ty, th, thumb_h, max_off,
                    );
                    if next != app.cal_scroll {
                        app.cal_scroll = next;
                        app.last_cal_scroll = std::time::Instant::now();
                        println!("CALENDAR_CALS_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                app.tracker.apply_cursor(&app.conn, app.win, &app.hits, &app.theme.theme);
            }
            Event::ButtonRelease(e) => {
                if e.detail == 1 && app.day_sb_drag.take().is_some() {
                    println!("CALENDAR_DAY_SB_DRAG_END offset={} max={}", app.day_scroll, app.day_max);
                    app.draw();
                }
                if e.detail == 1 && app.search_sb_drag.take().is_some() {
                    println!("CALENDAR_SEARCH_SB_DRAG_END offset={} max={}", app.search_scroll, app.search_max);
                    app.draw();
                }
                if e.detail == 1 && app.week_sb_drag.take().is_some() {
                    println!("CALENDAR_WEEK_SB_DRAG_END offset={} max={}", app.week_scroll, app.week_max);
                    app.draw();
                }
                if e.detail == 1 && app.cal_sb_drag.take().is_some() {
                    app.last_cal_scroll = std::time::Instant::now();
                    let cal_max = app.cal_geom_now().max_off;
                    println!("CALENDAR_CALS_SB_DRAG_END offset={} max={}",
                        app.cal_scroll, cal_max);
                    app.draw();
                }
            }
            Event::ButtonPress(e) => {
                app.tracker.focused = None;
                let (x, y) = (e.event_x as i32, e.event_y as i32);
                if e.detail == 4 || e.detail == 5 {
                    // v0.0.170: wheel over the calendars
                    // list scrolls it only (3 row pitches
                    // per notch via scroll_factor, natural
                    // default: button 4 down, 5 up).
                    let cg = app.cal_geom_now();
                    let csw = app.theme.metrics.calendar_sidebar_width;
                    if app.dialog.is_none() && app.editor.is_none()
                        && x < csw && y >= cg.top && y < cg.top + cg.view_h
                        && cg.max_off > 0 {
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * cal_pitch(&app.theme.metrics) as f64
                            * app.theme.metrics.scroll_factor()) as i32;
                        app.cal_scroll_by(delta);
                        app.draw();
                    }
                    // v0.0.105: wheel over the search
                    // results list scrolls that list only
                    // (one row pitch per notch at
                    // scroll_speed 1).
                    let (spx, sly, spw, slh) = app.search_pane;
                    if !app.query.text.is_empty()
                        && app.editor.is_none() && app.dialog.is_none()
                        && x >= spx && x < spx + spw + 11
                        && y >= sly && y < sly + slh && app.search_max > 0 {
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * (search_pitch(&app.theme.metrics) as f64 / 3.0)
                            * app.theme.metrics.scroll_factor()) as i32;
                        app.search_scroll = (app.search_scroll + delta).clamp(0, app.search_max);
                        app.last_search_scroll = std::time::Instant::now();
                        println!("CALENDAR_SEARCH_SCROLL offset={} max={} results={}",
                            app.search_scroll, app.search_max,
                            app.search_results().len());
                        app.draw();
                    }
                    // v0.0.104: wheel over the Day pane
                    // scrolls that pane only (one card
                    // pitch per notch at scroll_speed 1).
                    let (px, gy, pw, ph) = app.day_pane;
                    if app.view == View::Day && app.query.text.is_empty()
                        && app.editor.is_none() && app.dialog.is_none()
                        && x >= px && x < px + pw + 11
                        && y >= gy && y < gy + ph && app.day_max > 0 {
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * (DAY_PITCH / 3) as f64
                            * app.theme.metrics.scroll_factor()) as i32;
                        app.day_scroll = (app.day_scroll + delta).clamp(0, app.day_max);
                        app.last_day_scroll = std::time::Instant::now();
                        println!("CALENDAR_DAY_SCROLL offset={} max={} events={}",
                            app.day_scroll, app.day_max,
                            app.day_events(app.selected).len());
                        app.draw();
                    }
                    // v0.0.106: wheel over the Week
                    // timed area scrolls the whole grid
                    // only (one card pitch per notch at
                    // scroll_speed 1).
                    let (wpx, wty, wpw, wvh) = app.week_pane;
                    if app.view == View::Week && app.query.text.is_empty()
                        && app.editor.is_none() && app.dialog.is_none()
                        && x >= wpx && x < wpx + wpw + 11
                        && y >= wty && y < wty + wvh && app.week_max > 0 {
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * (week_pitch(&app.theme.metrics) / 3) as f64
                            * app.theme.metrics.scroll_factor()) as i32;
                        app.week_scroll = (app.week_scroll + delta).clamp(0, app.week_max);
                        app.last_week_scroll = std::time::Instant::now();
                        let ws = app.week_start();
                        let busiest = (0..7)
                            .map(|i| app.day_events(add_days(ws, i)).iter()
                                .filter(|ev| !ev.all_day).count())
                            .max().unwrap_or(0);
                        println!("CALENDAR_WEEK_SCROLL offset={} max={} timed={}",
                            app.week_scroll, app.week_max, busiest);
                        app.draw();
                    }
                } else if e.detail == 3 {
                    if let Some(action) = app.hits.at(x, y) {
                        if let Some(rest) = action.strip_prefix("event:") {
                            if let Some((id, date)) = rest.rsplit_once(':') {
                                let (id, occ) =
                                    (id.to_string(), parse_date(date).unwrap_or(app.selected));
                                app.open_event_menu(&id, occ, e.root_x as i32, e.root_y as i32);
                            }
                        } else if let Some(d) = action
                            .strip_prefix("day:")
                            .or_else(|| action.strip_prefix("year-day:"))
                        {
                            if let Some(date) = parse_date(d) {
                                app.open_day_menu(date, e.root_x as i32, e.root_y as i32);
                            }
                        } else if let Some(id) = action.strip_prefix("cal:") {
                            let id = id.to_string();
                            app.open_cal_menu(&id, e.root_x as i32, e.root_y as i32);
                        }
                    }
                    app.draw();
                } else if e.detail == 1 {
                    if app.picker.is_some() {
                        let outcome = {
                            let m = app.theme.metrics.clone();
                            app.picker.as_mut().and_then(|(p, _)| {
                                p.press(x, y, app.w, app.h, &m)
                            })
                        };
                        app.picker_outcome(outcome);
                    } else if app.cal_scrollbar_press(x, y) {
                        // consumed by the calendars scrollbar
                    } else if app.search_scrollbar_press(x, y) {
                        // consumed by the search scrollbar
                    } else if app.day_scrollbar_press(x, y) {
                        // consumed by the Day scrollbar
                    } else if app.week_scrollbar_press(x, y) {
                        // consumed by the Week scrollbar
                    } else if let Some(action) = app.hits.at(x, y) {
                        // Double-click a day opens the new-event
                        // editor (macOS); single click selects.
                        if let Some(d) = action.strip_prefix("day:") {
                            if let Some(date) = parse_date(d) {
                                if app.selected == date && app.editor.is_none() {
                                    app.open_editor_new(date);
                                    app.draw();
                                    let _ = app.conn.flush();
                                    continue;
                                }
                            }
                        }
                        app.act(&action);
                    }
                }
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

    fn ev(recur: &str, date: Date) -> CalEvent {
        CalEvent {
            id: "e1".into(),
            title: "Standup".into(),
            date,
            start: (9, 30),
            end: (10, 0),
            notes: String::new(),
            location: "Room 1".into(),
            calendar: "work".into(),
            recur: recur.into(),
            recur_until: None,
            recur_interval: 1,
            reminder_min: 15,
            notified_for: String::new(),
            all_day: false,
            end_date: None,
            invitees: Vec::new(),
            exdates: Vec::new(),
        }
    }

    #[test]
    fn pick_button_reserved_inside_card() {
        for fw in [200, 300, 416, 600] {
            let w = pick_field_width(fw, 8);
            assert!(w + 8 + 76 <= fw, "fw={fw} w={w}");
            assert!(w >= 90);
        }
    }

    #[test]
    fn recurrence_occurrences() {
        let weekly = ev(
            "weekly",
            Date {
                y: 2026,
                m: 12,
                d: 7,
            },
        );
        assert!(occurs_on(
            &weekly,
            Date {
                y: 2026,
                m: 12,
                d: 14
            }
        ));
        assert!(!occurs_on(
            &weekly,
            Date {
                y: 2026,
                m: 12,
                d: 15
            }
        ));
        assert_eq!(
            next_occurrence(
                &weekly,
                Date {
                    y: 2026,
                    m: 12,
                    d: 10
                }
            ),
            Some(Date {
                y: 2026,
                m: 12,
                d: 14
            })
        );
        let monthly = ev(
            "monthly",
            Date {
                y: 2026,
                m: 1,
                d: 31,
            },
        );
        assert!(occurs_on(
            &monthly,
            Date {
                y: 2026,
                m: 2,
                d: 28
            }
        ));
        let mut bounded = ev(
            "daily",
            Date {
                y: 2026,
                m: 12,
                d: 1,
            },
        );
        bounded.recur_until = Some(Date {
            y: 2026,
            m: 12,
            d: 3,
        });
        assert!(occurs_on(
            &bounded,
            Date {
                y: 2026,
                m: 12,
                d: 3
            }
        ));
        assert!(!occurs_on(
            &bounded,
            Date {
                y: 2026,
                m: 12,
                d: 4
            }
        ));
        assert_eq!(
            next_occurrence(
                &bounded,
                Date {
                    y: 2026,
                    m: 12,
                    d: 4
                }
            ),
            None
        );
    }

    #[test]
    fn ics_interval_count_trigger_and_invalid_dates() {
        let mut cals = default_calendars();
        let text = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:x1\r\nDTSTART:20261207T093000\r\nDTEND:20261207T100000\r\nSUMMARY:Biweekly\r\nRRULE:FREQ=WEEKLY;INTERVAL=2;COUNT=3\r\nBEGIN:VALARM\r\nTRIGGER:-P1DT2H30M\r\nEND:VALARM\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:bad\r\nDTSTART:20261340T256000\r\nSUMMARY:Bad date keeps default, no invalid fields\r\nRRULE:FREQ=HOURLY\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let back = import_ics(text, &mut cals);
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].recur_interval, 2);
        // COUNT=3 biweekly from Dec 7: Dec 7, 21, Jan 4.
        assert_eq!(back[0].recur_until, Some(Date { y: 2027, m: 1, d: 4 }));
        assert!(occurs_on(&back[0], Date { y: 2026, m: 12, d: 21 }));
        assert!(!occurs_on(&back[0], Date { y: 2026, m: 12, d: 14 }));
        assert_eq!(back[0].reminder_min, 1440 + 150);
        assert_eq!(back[1].recur, "none");
        assert!(back[1].date.m >= 1 && back[1].date.m <= 12 && back[1].start.0 <= 23);
        assert_eq!(parse_trigger("-PT1H30M"), Some(90));
        assert_eq!(parse_trigger("-P99999999999999999D"), None);
        assert_eq!(parse_trigger("PT0M"), Some(0));
        assert_eq!(parse_ics_dt("20260229T090000"), None);
        assert!(parse_ics_dt("20240229T090000").is_some());
        // Export keeps INTERVAL.
        let out = export_ics(&cals, &back[..1]);
        assert!(out.contains("RRULE:FREQ=WEEKLY;INTERVAL=2;UNTIL=20270104T235959"), "{}", out);
    }

    #[test]
    fn r130_exdate_deleted_occurrence_stays_deleted() {
        let mut cals = default_calendars();
        let text = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:x2\r\nDTSTART:20261207T093000\r\nDTEND:20261207T100000\r\nSUMMARY:Weekly\r\nRRULE:FREQ=WEEKLY\r\nEXDATE:20261221T093000,20261228T093000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let back = import_ics(text, &mut cals);
        assert_eq!(back.len(), 1);
        assert!(occurs_on(&back[0], Date { y: 2026, m: 12, d: 14 }));
        assert!(!occurs_on(&back[0], Date { y: 2026, m: 12, d: 21 }), "EXDATE occurrence must not occur");
        assert!(!occurs_on(&back[0], Date { y: 2026, m: 12, d: 28 }));
        assert!(occurs_on(&back[0], Date { y: 2027, m: 1, d: 4 }));
        let out = export_ics(&cals, &back);
        assert!(out.contains("EXDATE:20261221T093000"), "{}", out);
        let mut cals2 = default_calendars();
        let back2 = import_ics(&out, &mut cals2);
        assert!(!occurs_on(&back2[0], Date { y: 2026, m: 12, d: 21 }), "round-trip keeps EXDATE");
    }

    #[test]
    fn ics_roundtrip_with_recur_location_alarm() {
        let calendars = default_calendars();
        let mut e = ev(
            "weekly",
            Date {
                y: 2026,
                m: 12,
                d: 10,
            },
        );
        e.title = "Dentist, check-up".into();
        e.invitees = vec!["alex@example.com".into(), "Sam Demo".into()];
        e.recur_until = Some(Date {
            y: 2027,
            m: 3,
            d: 1,
        });
        let text = export_ics(&calendars, &[e]);
        assert!(text.contains("RRULE:FREQ=WEEKLY;UNTIL=20270301"));
        assert!(text.contains("LOCATION:Room 1"));
        assert!(text.contains("TRIGGER:-PT15M"));
        let mut cals = default_calendars();
        let back = import_ics(&text, &mut cals);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].recur, "weekly");
        assert_eq!(
            back[0].recur_until,
            Some(Date {
                y: 2027,
                m: 3,
                d: 1
            })
        );
        assert_eq!(back[0].location, "Room 1");
        assert_eq!(back[0].reminder_min, 15);
        assert_eq!(back[0].calendar, "work");
        assert!(!back[0].all_day);
        assert_eq!(back[0].invitees, vec!["alex@example.com".to_string(), "Sam Demo".to_string()]);
        assert_eq!(parse_invitees(" a@b.c , Sam ,, "), vec!["a@b.c".to_string(), "Sam".to_string()]);
    }

    #[test]
    fn ics_valarm_roundtrip_edge_reminders() {
        // The 15-minute case is covered by
        // ics_roundtrip_with_recur_location_alarm; pin the
        // editor cycle's edges: at-time (0), hourly (60),
        // day-before (1440), and none (-1, no VALARM at all).
        let calendars = default_calendars();
        for (reminder, trigger) in [
            (0, "TRIGGER:PT0M"),
            (60, "TRIGGER:-PT1H"),
            (1440, "TRIGGER:-P1D"),
        ] {
            let mut e = ev(
                "none",
                Date {
                    y: 2026,
                    m: 12,
                    d: 10,
                },
            );
            e.reminder_min = reminder;
            let text = export_ics(&calendars, &[e]);
            assert!(text.contains("BEGIN:VALARM"), "reminder {}", reminder);
            assert!(text.contains(trigger), "reminder {}: {}", reminder, text);
            let mut cals = default_calendars();
            let back = import_ics(&text, &mut cals);
            assert_eq!(back.len(), 1);
            assert_eq!(back[0].reminder_min, reminder);
        }
        let mut e = ev(
            "none",
            Date {
                y: 2026,
                m: 12,
                d: 10,
            },
        );
        e.reminder_min = -1;
        let text = export_ics(&calendars, &[e]);
        assert!(!text.contains("VALARM"), "{}", text);
        let mut cals = default_calendars();
        let back = import_ics(&text, &mut cals);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].reminder_min, -1);
    }

    #[test]
    fn ics_all_day_roundtrip_single_and_multi_day() {
        let calendars = default_calendars();
        let mut single = ev(
            "none",
            Date {
                y: 2026,
                m: 12,
                d: 25,
            },
        );
        single.all_day = true;
        single.end_date = Some(single.date);
        let mut multi = ev(
            "none",
            Date {
                y: 2026,
                m: 12,
                d: 30,
            },
        );
        multi.id = "e2".into();
        multi.all_day = true;
        // Inclusive end Jan 2 -> exclusive DTEND Jan 3.
        multi.end_date = Some(Date {
            y: 2027,
            m: 1,
            d: 2,
        });
        let text = export_ics(&calendars, &[single, multi]);
        assert!(text.contains("DTSTART;VALUE=DATE:20261225"), "{}", text);
        assert!(text.contains("DTEND;VALUE=DATE:20261226"), "{}", text);
        assert!(text.contains("DTSTART;VALUE=DATE:20261230"), "{}", text);
        assert!(text.contains("DTEND;VALUE=DATE:20270103"), "{}", text);
        assert!(!text.contains("DTSTART:2026"), "{}", text);
        let mut cals = default_calendars();
        let back = import_ics(&text, &mut cals);
        assert_eq!(back.len(), 2);
        assert!(back[0].all_day);
        assert_eq!(
            back[0].end_date,
            Some(Date {
                y: 2026,
                m: 12,
                d: 25
            })
        );
        assert!(back[1].all_day);
        assert_eq!(
            back[1].end_date,
            Some(Date {
                y: 2027,
                m: 1,
                d: 2
            })
        );
        // Span occurs on every covered day, not the exclusive end.
        assert!(occurs_on(
            &back[1],
            Date {
                y: 2026,
                m: 12,
                d: 31
            }
        ));
        assert!(occurs_on(
            &back[1],
            Date {
                y: 2027,
                m: 1,
                d: 2
            }
        ));
        assert!(!occurs_on(
            &back[1],
            Date {
                y: 2027,
                m: 1,
                d: 3
            }
        ));
    }

    #[test]
    fn ics_import_value_date_and_bare_date() {
        let text = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a1\r\n\
            SUMMARY:Holiday\r\nDTSTART;VALUE=DATE:20261225\r\n\
            DTEND;VALUE=DATE:20261226\r\nEND:VEVENT\r\n\
            BEGIN:VEVENT\r\nUID:a2\r\nSUMMARY:Bare\r\n\
            DTSTART:20270101\r\nEND:VEVENT\r\n\
            BEGIN:VEVENT\r\nUID:a3\r\nSUMMARY:Timed\r\n\
            DTSTART:20270101T090000\r\nDTEND:20270101T100000\r\n\
            END:VEVENT\r\nEND:VCALENDAR\r\n";
        let mut cals = default_calendars();
        let back = import_ics(text, &mut cals);
        assert_eq!(back.len(), 3);
        assert!(back[0].all_day);
        assert_eq!(
            back[0].date,
            Date {
                y: 2026,
                m: 12,
                d: 25
            }
        );
        assert_eq!(back[0].end_date, Some(back[0].date));
        // Bare 8-digit DTSTART, no DTEND: single all-day.
        assert!(back[1].all_day);
        assert_eq!(back[1].end_date, Some(back[1].date));
        // Timed stays timed.
        assert!(!back[2].all_day);
        assert_eq!(back[2].end_date, None);
        assert_eq!(back[2].start, (9, 0));
    }

    #[test]
    fn day_uncapped_and_scrolls() {
        // v0.0.104: events past the old break are
        // reachable — 1 all-day chip + 14 timed cards
        // in a 480px pane (980x620 window): content
        // 972, max offset 492 puts the last card's
        // bottom exactly at the pane bottom; fits ->
        // no scrollbar.
        assert_eq!(day_content_h(1, 14, 16, 8), 978); // v0.0.214 chip 26
        assert_eq!(day_max(1, 14, 16, 8, 480), 498);
        assert_eq!(day_content_h(0, 7, 16, 8), 458);
        assert_eq!(day_max(0, 7, 16, 8, 480), 0);
        assert_eq!(day_max(2, 0, 16, 8, 480), 0);
        assert_eq!(day_max(1, 14, 16, 8, 0), 0);
        // Last card top at max offset is inside the pane.
        let last_top = 6 + 16 + 28 + 8 + 13 * DAY_PITCH - 492;
        assert_eq!(last_top + DAY_CARD_H, 480);
        assert!(day_scrollbar(260, 696, 96, 480, 0, 0).is_none());
        let sb = day_scrollbar(260, 696, 96, 480, 492, 0).expect("scrollbar");
        assert_eq!((sb.track_x, sb.track_y, sb.track_h, sb.max_off, sb.page),
                   (961, 96, 480, 492, 480));
        assert_eq!(sb.thumb_y, 96);
        let end = day_scrollbar(260, 696, 96, 480, 492, 492).expect("scrollbar");
        assert_eq!(end.thumb_y + end.thumb_h, 96 + 480);
        // Offsets clamp at both ends in the geometry.
        let over = day_scrollbar(260, 696, 96, 480, 492, 9999).expect("scrollbar");
        assert_eq!(over.thumb_y, end.thumb_y);
        let under = day_scrollbar(260, 696, 96, 480, 492, -3).expect("scrollbar");
        assert_eq!(under.thumb_y, 96);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            end.thumb_y + 5, 5, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 492);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            9999, 5, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 492);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            -9999, 5, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 0);
    }

    #[test]
    fn search_uncapped_and_scrolls() {
        // v0.0.105: matches past the old h - 70 break
        // are reachable — 24 matches in a 450px list
        // (980x620 window, header fixed above it):
        // content 1100 (two-line pitch 46), max offset 650 puts the last
        // row's bottom exactly at the list bottom;
        // 9 matches fit -> no scrollbar.
        assert_eq!(search_content_h(24, &markhor_theme::Metrics::default()), 1100);
        assert_eq!(search_max(24, 450, &markhor_theme::Metrics::default()), 650);
        assert_eq!(search_content_h(9, &markhor_theme::Metrics::default()), 410);
        assert_eq!(search_max(9, 450, &markhor_theme::Metrics::default()), 0);
        assert_eq!(search_max(0, 450, &markhor_theme::Metrics::default()), 0);
        assert_eq!(search_max(24, 0, &markhor_theme::Metrics::default()), 0);
        // Last row top at max offset is inside the list.
        let last_top = 23 * search_pitch(&markhor_theme::Metrics::default()) - 650;
        assert_eq!(last_top + search_row_h(&markhor_theme::Metrics::default()), 450);
        assert!(search_scrollbar(260, 696, 126, 450, 0, 0).is_none());
        let sb = search_scrollbar(260, 696, 126, 450, 650, 0).expect("scrollbar");
        assert_eq!((sb.track_x, sb.track_y, sb.track_h, sb.max_off, sb.page),
                   (961, 126, 450, 650, 450));
        assert_eq!(sb.thumb_y, 126);
        let end = search_scrollbar(260, 696, 126, 450, 650, 650).expect("scrollbar");
        assert_eq!(end.thumb_y + end.thumb_h, 126 + 450);
        // Offsets clamp at both ends in the geometry.
        let over = search_scrollbar(260, 696, 126, 450, 650, 9999).expect("scrollbar");
        assert_eq!(over.thumb_y, end.thumb_y);
        let under = search_scrollbar(260, 696, 126, 450, 650, -3).expect("scrollbar");
        assert_eq!(under.thumb_y, 126);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            end.thumb_y + 5, 5, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 650);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            9999, 5, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 650);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            -9999, 5, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 0);
    }

    #[test]
    fn week_uncapped_and_scrolls() {
        // v0.0.106: timed cards past the old column-
        // bottom break are reachable — busiest column
        // 20 timed cards in a 416px timed area
        // (980x620 window, headers fixed above it):
        // content 916 (two-line pitch 46), max offset 500 puts the last
        // card's bottom exactly at the column bottom;
        // 8 cards fit -> no scrollbar.
        assert_eq!(week_content_h(20, &markhor_theme::Metrics::default()), 916);
        assert_eq!(week_max(20, 416, &markhor_theme::Metrics::default()), 500);
        assert_eq!(week_content_h(8, &markhor_theme::Metrics::default()), 364);
        assert_eq!(week_max(8, 416, &markhor_theme::Metrics::default()), 0);
        assert_eq!(week_max(0, 416, &markhor_theme::Metrics::default()), 0);
        assert_eq!(week_max(20, 0, &markhor_theme::Metrics::default()), 0);
        // Last card top at max offset is inside the area.
        let last_top = 19 * week_pitch(&markhor_theme::Metrics::default()) - 500;
        assert_eq!(last_top + WEEK_CARD_H, 416);
        assert!(week_scrollbar(260, 696, 160, 416, 0, 0).is_none());
        let sb = week_scrollbar(260, 696, 160, 416, 500, 0).expect("scrollbar");
        assert_eq!((sb.track_x, sb.track_y, sb.track_h, sb.max_off, sb.page),
                   (961, 160, 416, 500, 416));
        assert_eq!(sb.thumb_y, 160);
        let end = week_scrollbar(260, 696, 160, 416, 500, 500).expect("scrollbar");
        assert_eq!(end.thumb_y + end.thumb_h, 160 + 416);
        // Offsets clamp at both ends in the geometry.
        let over = week_scrollbar(260, 696, 160, 416, 500, 9999).expect("scrollbar");
        assert_eq!(over.thumb_y, end.thumb_y);
        let under = week_scrollbar(260, 696, 160, 416, 500, -3).expect("scrollbar");
        assert_eq!(under.thumb_y, 160);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            end.thumb_y + 5, 5, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 500);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            9999, 5, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 500);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            -9999, 5, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 0);
    }

    #[test]
    fn calendars_list_scroll_geometry() {
        let m = markhor_theme::Metrics::default();
        // 14 calendars at client h 572: content 448,
        // viewport capped at 368 so New Calendar
        // (456..482) stays clear of Import (490).
        let g = cal_geom(236, 572, 14, 0, CAL_FOOT_INSET, &m);
        assert_eq!((g.top, g.view_h, g.content_h, g.max_off), (82, 368, 448, 80));
        assert_eq!((g.rows, g.new_y, g.track_x, g.page), (14, 456, 226, 368));
        assert!(g.new_y + m.button_height <= 572 - CAL_FOOT_INSET - m.spacing_sm);
        assert_eq!(g.thumb_y, 82);
        assert!(g.thumb_h >= 28 && g.thumb_h < 368);
        let end = cal_geom(236, 572, 14, 80, CAL_FOOT_INSET, &m);
        assert_eq!(end.thumb_y + end.thumb_h, 82 + 368);
        // Last row bottom lands exactly at viewport foot.
        assert_eq!(13 * cal_pitch(&m) + cal_pitch(&m) - 80, 368);
        // Offsets clamp for the thumb.
        assert_eq!(cal_geom(236, 572, 14, 9999, CAL_FOOT_INSET, &m).thumb_y, end.thumb_y);
        assert_eq!(cal_geom(236, 572, 14, -50, CAL_FOOT_INSET, &m).thumb_y, 82);
        // 12 calendars used to overlap Import; now capped.
        let twelve = cal_geom(236, 572, 12, 0, CAL_FOOT_INSET, &m);
        assert_eq!((twelve.view_h, twelve.max_off, twelve.new_y), (368, 16, 456));
        // Fits (3 calendars): no overflow, no thumb,
        // New Calendar exactly where it was (82+96+6).
        let fit = cal_geom(236, 572, 3, 0, CAL_FOOT_INSET, &m);
        assert_eq!((fit.view_h, fit.max_off, fit.thumb_h, fit.new_y), (96, 0, 0, 184));
        // Shared drag/track math reaches both ends and
        // pages one viewport.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 10, 82, 368, g.thumb_h, 80), 80);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 10, 82, 368, g.thumb_h, 80), 0);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(440, 82, 368, 0, 80, 368, false), 80);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(90, 82, 368, 80, 80, 368, false), 0);
    }

    #[test]
    fn calendars_reveal_clamp() {
        let m = markhor_theme::Metrics::default();
        // Last calendar from the top: revealed at max
        // offset (the create case); first back to 0.
        assert_eq!(cal_reveal(13, 14, 572, 0, CAL_FOOT_INSET, &m), 80);
        assert_eq!(cal_reveal(0, 14, 572, 80, CAL_FOOT_INSET, &m), 0);
        // Minimum scroll for rows just past the fold.
        assert_eq!(cal_reveal(12, 14, 572, 0, CAL_FOOT_INSET, &m), 48);
        assert_eq!(cal_reveal(11, 14, 572, 0, CAL_FOOT_INSET, &m), 16);
        // Already visible: offset unchanged.
        assert_eq!(cal_reveal(5, 14, 572, 0, CAL_FOOT_INSET, &m), 0);
        assert_eq!(cal_reveal(5, 14, 572, 40, CAL_FOOT_INSET, &m), 40);
        // Fits: always 0.
        assert_eq!(cal_reveal(2, 3, 572, 0, CAL_FOOT_INSET, &m), 0);
    }

    #[test]
    fn calendar_header_bounded() {
        let m = markhor_theme::Metrics::default();
        assert_eq!((m.calendar_header_title_min_width,
                    m.calendar_today_button_min_width), (120, 70));
        // Default 1120 wide: px=260, pw=836. Segment
        // button 58 (measured "Month" at font 11) and
        // Today measured under the floor: exact old
        // geometry — seg_x = 1120-24-62*4 = 848, right
        // edge 1116-4, nav 40+8+70+8+40 at px.
        let g = header_geom(260, 836, 58, 57, &m);
        assert_eq!(g.seg_natural, 244);
        assert_eq!(g.seg_total, 244);
        assert_eq!(g.seg_x, 848);
        assert_eq!(g.seg_widths, [58, 58, 58, 58]);
        assert_eq!(g.title_max, 848 - 260 - 12);
        assert_eq!(g.today_natural, 70);
        assert_eq!(g.nav_widths, [40, 70, 40]);
        assert_eq!(g.nav_total, 166);
        // Narrow 700 wide / font_size 17 segment 79,
        // Today measured 75: segments shrink to keep
        // the 120 title minimum, Today grows past 70.
        let g = header_geom(260, 416, 79, 75, &m);
        assert_eq!(g.seg_natural, 328);
        assert!(g.seg_total < g.seg_natural, "{g:?}");
        assert_eq!(g.title_max, 120);
        assert_eq!(g.seg_x, 260 + 120 + 12);
        assert_eq!(g.seg_x + g.seg_total, 260 + 416 - 4);
        assert_eq!(g.today_natural, 75);
        assert_eq!(g.nav_widths, [40, 75, 40]);
        // Very narrow 560: bound wins, everything
        // still inside the pane, title keeps 120.
        let g = header_geom(260, 276, 79, 75, &m);
        assert_eq!(g.title_max, 120);
        assert!(g.seg_x >= 260 + 120);
        assert_eq!(g.seg_x + g.seg_total, 260 + 276 - 4);
        assert!(g.nav_total <= 276);
        // Invariant sweep: segments + title never
        // overlap, right edge pinned, nav bounded.
        for pw in (0..=900).step_by(7) {
            for seg_btn in [0, 40, 58, 79, 140] {
                let g = header_geom(260, pw, seg_btn, 75, &m);
                assert!(g.seg_widths.iter().all(|w| *w >= 0));
                if pw >= 136 {
                    assert!(g.title_max >= 120 || g.seg_total == g.seg_natural,
                        "pw={pw} seg={seg_btn} {g:?}");
                }
                assert!(g.seg_x + g.seg_total <= 260 + pw.max(0),
                    "pw={pw} seg={seg_btn} {g:?}");
                assert!(g.nav_total <= pw.max(0),
                    "pw={pw} {g:?}");
                assert!(g.nav_widths.iter().all(|w| *w >= 0));
            }
        }
    }

    #[test]
    fn calendar_year_bounded() {
        let m = markhor_theme::Metrics::default();
        assert_eq!(m.calendar_year_min_font_size, 8);
        // Default 1120 wide: pw=836, ph=520. Exact old
        // geometry and natural type (measured widths
        // fit their block/cell).
        let g = year_geom(836, 520, 78, 9, 12, &m);
        assert_eq!((g.block_w, g.block_h, g.header_h, g.wd_h,
                    g.cell_w, g.cell_h),
                   (197, 162, 21, 14, 28, 21));
        assert_eq!((g.heading_font, g.caption_font, g.day_font),
                   (13.0, 10.0, 10.0));
        // Narrow 700 wide / font_size 17 roles
        // (heading 19, caption/small 15): pw=416 gives
        // 92 px blocks and 13 px cells; every role
        // scales down so its measured width fits.
        let mut big = m.clone();
        big.heading_font_size = 19.0;
        big.caption_font_size = 15.0;
        big.small_font_size = 15.0;
        let g = year_geom(416, 520, 114, 14, 18, &big);
        assert_eq!((g.block_w, g.cell_w, g.cell_h), (92, 13, 19));
        assert!(g.heading_font < 19.0, "{g:?}");
        assert!(g.caption_font < 15.0, "{g:?}");
        assert!(g.day_font < 15.0, "{g:?}");
        assert!(114.0 * g.heading_font / 19.0 <= 92.0 + 0.01);
        assert!(14.0 * g.caption_font / 15.0 <= 13.0 + 0.01);
        assert!(18.0 * g.day_font / 15.0 <= 13.0 + 0.01);
        assert!(g.day_font <= (g.cell_h - big.spacing_xs) as f64);
        // Invariant sweep: fonts stay within
        // [floor, natural], geometry never negative,
        // and above the floor the fit always holds.
        for pw in (0..=900).step_by(7) {
            for ph in [0, 120, 300, 520, 900] {
                let g = year_geom(pw, ph, 114, 14, 18, &big);
                assert!(g.block_w >= 0 && g.block_h >= 0
                        && g.cell_w >= 0 && g.cell_h >= 0,
                        "pw={pw} ph={ph} {g:?}");
                for (font, nat, measured, avail) in [
                    (g.heading_font, 19.0, 114.0, g.block_w),
                    (g.caption_font, 15.0, 14.0, g.cell_w),
                    (g.day_font, 15.0, 18.0, g.cell_w),
                ] {
                    assert!(font >= 8.0 && font <= nat,
                            "pw={pw} ph={ph} {g:?}");
                    if font > 8.0 {
                        assert!(measured * font / nat
                                <= avail as f64 + 0.01,
                                "pw={pw} ph={ph} {g:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn calendar_footer_measured() {
        let m = markhor_theme::Metrics::default();
        assert_eq!((m.calendar_new_button_min_width,
                    m.calendar_footer_button_min_width), (128, 100));
        // Default sidebar 236, font_size 11 measured
        // widths under the floors: exact old geometry
        // (New 128, Import/Export 100+8+100, Event 208).
        let g = footer_geom(236, 96, 82, 84, &m);
        assert_eq!((g.avail, g.new_w, g.import_w, g.export_w,
                    g.event_w, g.stacked, g.foot_inset),
                   (208, 128, 100, 100, 208, false, CAL_FOOT_INSET));
        // font_size 17 measured widths past the fixed
        // widths: New grows to its label, the
        // Import/Export pair stacks full-width and the
        // footer inset grows by one button row.
        let g = footer_geom(236, 148, 126, 128, &m);
        assert_eq!((g.new_w, g.import_w, g.export_w, g.stacked),
                   (148, 208, 208, true));
        assert_eq!(g.foot_inset,
                   CAL_FOOT_INSET + m.button_height + m.spacing_md);
        // The taller footer shrinks the calendars-list
        // cap: New Calendar stays clear of the stacked
        // Import row (h - foot_inset) with 14 calendars.
        let cg = cal_geom(236, 572, 14, 0, g.foot_inset, &m);
        assert!(cg.new_y + m.button_height
                <= 572 - g.foot_inset - m.spacing_sm, "{cg:?}");
        assert!(cg.max_off > 80, "{cg:?}");
        // A pair that fits grown but unstacked keeps
        // its measured widths side by side.
        let g = footer_geom(300, 148, 126, 128, &m);
        assert_eq!((g.import_w, g.export_w, g.stacked), (126, 128, false));
        // Invariant sweep: every button inside the
        // sidebar inner width, widths cover the
        // measured labels whenever the sidebar can,
        // stacked exactly when the pair overflows.
        for sw in (0..=420).step_by(7) {
            for (n, i, e) in [(96, 82, 84), (148, 126, 128), (260, 240, 250)] {
                let g = footer_geom(sw, n, i, e, &m);
                assert!(g.new_w >= 0 && g.new_w <= g.avail, "sw={sw} {g:?}");
                assert!(g.import_w >= 0 && g.import_w <= g.avail.max(100.min(g.avail)) || g.stacked,
                        "sw={sw} {g:?}");
                assert!(g.export_w >= 0, "sw={sw} {g:?}");
                if g.stacked {
                    assert_eq!((g.import_w, g.export_w), (g.avail, g.avail));
                    assert!(g.foot_inset > CAL_FOOT_INSET);
                } else {
                    assert!(g.import_w + m.spacing_sm + g.export_w <= g.avail,
                            "sw={sw} {g:?}");
                    assert_eq!(g.foot_inset, CAL_FOOT_INSET);
                }
                if n <= g.avail {
                    assert!(g.new_w >= n, "sw={sw} {g:?}");
                }
                if i <= g.avail && e <= g.avail {
                    assert!(g.import_w >= i && g.export_w >= e,
                            "sw={sw} {g:?}");
                }
            }
        }
    }

    #[test]
    fn calendar_month_day_measured() {
        let m = markhor_theme::Metrics::default();
        assert_eq!(m.calendar_month_day_min_size, 22);
        // Default 1120 wide: pw=836, ph=520, measured
        // two-digit day under the floor: exact old
        // geometry (22 box, chips at cy+30, 2 chips).
        let g = month_geom(836, 520, 17, 15, &m);
        assert_eq!((g.cell_w, g.cell_h, g.day_d, g.chip_y,
                    g.max_chips, g.more_max_w),
                   (119, 82, 22, 30, 2, 103));
        // font_size 17: measured day past the fixed
        // 22 box (ellipsised to "..." pre-v0.0.181):
        // box/circle grows one pixel past the
        // measured width, chips shift below it.
        let g = month_geom(836, 520, 27, 23, &m);
        assert_eq!((g.day_d, g.chip_y), (28, 36));
        assert!(g.day_d > 27, "{g:?}");
        assert_eq!(g.max_chips, 1);
        // "+n more" takes the last chip row when it
        // would paint over the next row (cell_h 68
        // in the proof geometry), keeps it when the
        // cell is tall enough.
        let g = month_geom(836, 432, 27, 17, &m);
        assert_eq!((g.cell_h, g.max_chips), (68, 1));
        assert_eq!(month_shown_chips(6, &g, 15), 0);
        assert_eq!(month_shown_chips(1, &g, 15), 1);
        let g = month_geom(836, 520, 27, 17, &m);
        assert_eq!(month_shown_chips(6, &g, 15), 1);
        // Default type in the proof cell keeps its
        // chip: the small "+n more" line fits under it.
        let g = month_geom(836, 432, 16, 10, &m);
        assert_eq!(month_shown_chips(6, &g, 10), 1);
        // Narrow 700 wide / font_size 17: pw=416,
        // 59 px cells still hold the grown box.
        let g = month_geom(416, 520, 27, 23, &m);
        assert_eq!((g.cell_w, g.day_d, g.more_max_w), (59, 28, 43));
        // Invariant sweep: box inside the cell,
        // covers the measured day whenever the cell
        // can, chips below the box and inside the
        // cell, "+n more" bounded to the cell.
        for pw in (0..=900).step_by(7) {
            for ph in [0, 120, 300, 520, 900] {
                for (dw, dh) in [(17, 15), (27, 23), (60, 40)] {
                    let g = month_geom(pw, ph, dw, dh, &m);
                    assert!(g.cell_w >= 0 && g.cell_h >= 0
                            && g.day_d >= 0 && g.max_chips >= 0
                            && g.more_max_w >= 0,
                            "pw={pw} ph={ph} {g:?}");
                    assert!(g.day_d <= (g.cell_w - 10).max(0)
                            || g.day_d == 0,
                            "pw={pw} ph={ph} {g:?}");
                    assert!(4 + g.day_d <= g.cell_h.max(4)
                            || g.day_d == 0,
                            "pw={pw} ph={ph} {g:?}");
                    let cap = (g.cell_w - 10).max(0)
                        .min((g.cell_h - 8).max(0));
                    if cap >= dw + 1 && cap >= dh {
                        assert!(g.day_d >= dw + 1,
                                "pw={pw} ph={ph} {g:?}");
                    }
                    assert_eq!(g.chip_y,
                               4 + g.day_d + m.spacing_xs);
                    if g.max_chips > 0 {
                        assert!(g.chip_y + g.max_chips * 23
                                <= g.cell_h - 2,
                                "pw={pw} ph={ph} {g:?}");
                    }
                    assert!(g.more_max_w <= g.cell_w,
                            "pw={pw} ph={ph} {g:?}");
                }
            }
        }
    }

    #[test]
    fn calendar_week_day_measured() {
        let m = markhor_theme::Metrics::default();
        assert_eq!(m.calendar_week_day_min_size, 26);
        // Default 1120 wide: pw=836, measured
        // two-digit day under the floor: exact old
        // geometry (26 box/circle, top gy+27, centre
        // gy+40, header 60, no all-day row).
        let g = week_geom(836, 16, 10, 0, 10, &m);
        assert_eq!((g.col_w, g.day_d, g.day_top, g.header_h,
                    g.all_day_rows, g.all_day_h, g.more_max_w,
                    g.overflow),
                   (119, 26, 27, 60, 0, 0, 103, false));
        // Two all-day events, no overflow: the old
        // all-day height (2 chip rows + spacing_sm).
        let g = week_geom(836, 16, 10, 2, 10, &m);
        assert_eq!((g.all_day_rows, g.all_day_h, g.overflow),
                   (2, 2 * 30 + m.spacing_sm, false)); // v0.0.214 chip_h 30
        // font_size 17: measured heading day past
        // the fixed 26 circle (spilled outside it
        // pre-v0.0.182): box/circle grows one pixel
        // past the measured width, header shifts
        // below it with a spacing_xs gap.
        let g = week_geom(836, 29, 14, 5, 15, &m);
        assert_eq!((g.day_d, g.header_h), (30, 27 + 30 + m.spacing_xs));
        assert!(g.day_d > 29, "{g:?}");
        // All-day overflow reserves the measured
        // "+n more" row inside all_day_h instead of
        // painting over the timed cards.
        assert_eq!((g.all_day_rows, g.all_day_h, g.overflow),
                   (3, 3 * 30 + 15 + m.spacing_xs, true));
        // Narrow 700 wide / font_size 17: pw=416,
        // 59 px columns still hold the grown box.
        let g = week_geom(416, 29, 14, 5, 15, &m);
        assert_eq!((g.col_w, g.day_d, g.more_max_w), (59, 30, 43));
        // Invariant sweep: box inside the column,
        // covers the measured day whenever the
        // column can, header below the box, all-day
        // rows capped with the "+n more" row
        // reserved exactly on overflow, "+n more"
        // bounded to the column.
        for pw in (0..=900).step_by(7) {
            for (dw, dh) in [(16, 10), (29, 14), (60, 40)] {
                for max_all_day in [0usize, 1, 3, 4, 9] {
                    let g = week_geom(pw, dw, dh, max_all_day, 15, &m);
                    assert!(g.col_w >= 0 && g.day_d >= 0
                            && g.all_day_h >= 0 && g.more_max_w >= 0,
                            "pw={pw} {g:?}");
                    assert!(g.day_d <= (g.col_w - 10).max(0),
                            "pw={pw} {g:?}");
                    if (g.col_w - 10).max(0) >= dw + 1
                        && (g.col_w - 10).max(0) >= dh {
                        assert!(g.day_d >= dw + 1,
                                "pw={pw} {g:?}");
                    }
                    assert_eq!(g.header_h,
                               60.max(g.day_top + g.day_d
                                      + m.spacing_xs));
                    assert_eq!(g.all_day_rows,
                               max_all_day.min(3) as i32);
                    assert_eq!(g.overflow, max_all_day > 3);
                    let chip_h = m.small_font_size.ceil() as i32 + 2 * m.spacing_sm + m.spacing_xs;
                    let want_h = if g.all_day_rows == 0 {
                        0
                    } else if g.overflow {
                        g.all_day_rows * chip_h + 15 + m.spacing_xs
                    } else {
                        g.all_day_rows * chip_h + m.spacing_sm
                    };
                    assert_eq!(g.all_day_h, want_h, "pw={pw} {g:?}");
                    assert!(g.more_max_w <= g.col_w,
                            "pw={pw} {g:?}");
                }
            }
        }
    }

    #[test]
    fn calendar_day_time_measured() {
        let m = markhor_theme::Metrics::default();
        assert_eq!(m.calendar_day_time_min_width, 120);
        assert_eq!(m.calendar_day_title_min_width, 120);
        // Default 1120 wide: pw=836, measured range
        // under the floor: exact old geometry (time
        // +16/120, title +140, width pw-156, all-day
        // header spacing_lg).
        let g = day_geom(836, 70, 10, &m);
        assert_eq!((g.time_x, g.time_col, g.title_x, g.title_w,
                    g.allday_max_w, g.allday_h, g.empty_w),
                   (16, 120, 140, 836 - 156, 836, 16, 836));
        // font_size 17: measured range past the fixed
        // 120 column (ellipsised pre-v0.0.183): the
        // column grows one pixel past it, the title
        // shifts with the spacing_xs gap, and the
        // all-day header grows past spacing_lg so the
        // first chip clears the label.
        let g = day_geom(836, 138, 15, &m);
        assert_eq!((g.time_col, g.title_x, g.title_w, g.allday_h),
                   (139, 16 + 139 + m.spacing_xs,
                    836 - (16 + 139 + m.spacing_xs) - 16,
                    15 + m.spacing_xs / 2));
        assert!(g.time_col > 138, "{g:?}");
        // Narrow 700 wide / font_size 17: pw=416, the
        // grown column still leaves the title minimum.
        let g = day_geom(416, 138, 15, &m);
        assert_eq!(g.time_col, 139);
        assert!(g.title_w >= m.calendar_day_title_min_width,
                "{g:?}");
        // Very narrow: the title minimum is preserved
        // and the time column yields (ellipsises).
        let g = day_geom(260, 138, 15, &m);
        assert_eq!(g.title_w, m.calendar_day_title_min_width);
        assert_eq!(g.time_col, 260 - 16 - m.spacing_xs - 16 - 120);
        // Invariant sweep: columns inside the card,
        // title minimum preserved whenever the pane
        // can hold it, time column covers the measured
        // range whenever the cap allows, label/empty
        // bounded to the pane, header never shrinks.
        for pw in (0..=900).step_by(7) {
            for (tw, ink) in [(70, 10), (138, 15), (220, 24)] {
                let g = day_geom(pw, tw, ink, &m);
                assert!(g.time_col >= 0 && g.title_w >= 0
                        && g.allday_max_w >= 0 && g.empty_w >= 0,
                        "pw={pw} {g:?}");
                assert_eq!(g.title_x,
                           g.time_x + g.time_col + m.spacing_xs,
                           "pw={pw} {g:?}");
                assert_eq!(g.title_w,
                           (pw.max(0) - g.title_x - 16).max(0),
                           "pw={pw} {g:?}");
                let avail = (pw - 16 - m.spacing_xs - 16).max(0);
                if avail >= m.calendar_day_title_min_width {
                    assert!(g.title_w
                            >= m.calendar_day_title_min_width,
                            "pw={pw} {g:?}");
                }
                if avail - m.calendar_day_title_min_width.min(avail)
                    >= tw + 1 {
                    assert!(g.time_col > tw, "pw={pw} {g:?}");
                }
                assert_eq!((g.allday_max_w, g.empty_w),
                           (pw.max(0), pw.max(0)), "pw={pw} {g:?}");
                assert_eq!(g.allday_h,
                           m.spacing_lg.max(ink + m.spacing_xs / 2),
                           "pw={pw} {g:?}");
            }
        }
    }
    #[test]
    fn calendar_search_header_empty_bounded() {
        let m = markhor_theme::Metrics::default();
        assert_eq!(m.calendar_search_empty_max_width, 600);
        // Default 1120 wide: px=260, pw=836. Header
        // bound is the pane, the empty box keeps
        // the old 600 px width, centred on the
        // pane (260+418; the old (px+w)/2 sat 12 px
        // right of centre), row text pw-20.
        let g = search_geom(260, 836, &m);
        assert_eq!((g.header_max_w, g.empty_cx, g.empty_w,
                    g.row_text_w),
                   (836, 260 + 418, 600, 836 - 20));
        // Narrow 700 wide: pw=416, the empty box is
        // pane-bounded instead of the fixed 600 px
        // clipping past the pane, still centred.
        let g = search_geom(260, 416, &m);
        assert_eq!((g.header_max_w, g.empty_cx, g.empty_w,
                    g.row_text_w),
                   (416, 260 + 208, 416, 416 - 20));
        // Invariant sweep: header/empty/row widths
        // inside the pane and never negative, empty
        // box centred on the pane and capped at the
        // token, row text clamped at 0.
        for px in [0, 260] {
            for pw in (-40..=900).step_by(7) {
                let g = search_geom(px, pw, &m);
                let bound = pw.max(0);
                assert_eq!(g.header_max_w, bound,
                           "px={px} pw={pw} {g:?}");
                assert_eq!(g.empty_w,
                           m.calendar_search_empty_max_width
                               .min(bound),
                           "px={px} pw={pw} {g:?}");
                assert_eq!(g.empty_cx, px + bound / 2,
                           "px={px} pw={pw} {g:?}");
                assert!(g.empty_cx - g.empty_w / 2 >= px
                        && g.empty_cx + g.empty_w / 2
                            <= px + bound,
                        "px={px} pw={pw} {g:?}");
                assert_eq!(g.row_text_w,
                           (bound - SEARCH_ROW_TEXT_X).max(0),
                           "px={px} pw={pw} {g:?}");
            }
        }
    }
}
