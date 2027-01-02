// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-reminders — Reminders for Markhor (v0.0.17 F2-A).
//!
//! Store: ~/.local/share/markhor/reminders.json (shared with the
//! Reminders widget; v0.0.17 extends it compatibly):
//!   {"lists":[{"name","colour"}],
//!    "items":[{"id","title","due_date","due_time","done",
//!              "notified","list","priority","flagged","notes",
//!              "subtasks":[{"id","title","done"}],
//!              "tags":["work"],
//!              "repeat":{"every":2,"unit":"week"}|null,
//!              "expanded":true}]}
//! priority 0=none 1=low(!) 2=medium(!!) 3=high(!!!). The
//! v0.0.22 keys (subtasks/tags/repeat/expanded) are optional on
//! load, so pre-v0.0.22 stores (and the widget) keep working.
//! Completing a repeating reminder reschedules the same item
//! to its next occurrence instead of marking it done. A due
//! check every 20 s fires a real desktop notification through
//! org.freedesktop.Notifications (markhor-notify) exactly once per
//! due time (`notified` persists). Headless hooks: `--check`
//! runs one due-check, `--list` prints lists + items.

// Shared per-app scaffolding (copied common.rs): this
// app does not use every helper the other apps do.
#[allow(dead_code)]
mod common;

use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;

use common::{
    dialog_geometry, draw_dialog, draw_field, shortcut_letter, swatch_hex, swatch_rgba, Dialog,
    Field,
    SWATCHES,
};
use markhor_appkit::{
    decode_key, fmt_date, fmt_time, parse_date, parse_time, DateTime, Hits, Key,
};
use markhor_theme::LiveTheme;

#[derive(Clone, Debug, PartialEq)]
struct Subtask {
    id: String,
    title: String,
    done: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RepeatUnit {
    Day,
    Week,
    Month,
    Year,
}

impl RepeatUnit {
    fn as_str(&self) -> &'static str {
        match self {
            RepeatUnit::Day => "day",
            RepeatUnit::Week => "week",
            RepeatUnit::Month => "month",
            RepeatUnit::Year => "year",
        }
    }
    fn parse(s: &str) -> Option<RepeatUnit> {
        match s {
            "day" => Some(RepeatUnit::Day),
            "week" => Some(RepeatUnit::Week),
            "month" => Some(RepeatUnit::Month),
            "year" => Some(RepeatUnit::Year),
            _ => None,
        }
    }
    /// Editor cycle order: None -> Day -> Week -> Month -> Year.
    fn cycle_index(&self) -> u8 {
        match self {
            RepeatUnit::Day => 1,
            RepeatUnit::Week => 2,
            RepeatUnit::Month => 3,
            RepeatUnit::Year => 4,
        }
    }
    fn from_cycle_index(i: u8) -> Option<RepeatUnit> {
        match i {
            1 => Some(RepeatUnit::Day),
            2 => Some(RepeatUnit::Week),
            3 => Some(RepeatUnit::Month),
            4 => Some(RepeatUnit::Year),
            _ => None,
        }
    }
}

/// Repeat every `every` units (every >= 1; 1 = daily/weekly/...).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Repeat {
    every: u32,
    unit: RepeatUnit,
    /// R140: anchored day-of-month for month/year steps
    /// (Jan 31 -> Feb 28 -> Mar 31, not Mar 28).
    /// 0 = unset (old stores), falls back to due day.
    anchor_day: u32,
}

/// "none" / "daily" / "weekly" / "monthly" / "yearly" /
/// "every-3-days" — used on rows, in --list and in markers.
fn repeat_label(repeat: Option<Repeat>) -> String {
    match repeat {
        None => "none".into(),
        Some(r) if r.every <= 1 => match r.unit {
            RepeatUnit::Day => "daily".into(),
            RepeatUnit::Week => "weekly".into(),
            RepeatUnit::Month => "monthly".into(),
            RepeatUnit::Year => "yearly".into(),
        },
        Some(r) => format!("every-{}-{}s", r.every, r.unit.as_str()),
    }
}

/// One repeat step from `due`, keeping the time of day. Month
/// and year steps clamp the ANCHORED day to the target
/// month's length (Jan 31 -> Feb 28 -> Mar 31; Feb 29 ->
/// Feb 28 -> Feb 29 in the next leap year).
fn advance_once(due: DateTime, repeat: Repeat) -> DateTime {
    let every = repeat.every.clamp(1, 999) as i64;
    let anchor = if repeat.anchor_day > 0 { repeat.anchor_day } else { due.date.d };
    let date = match repeat.unit {
        RepeatUnit::Day | RepeatUnit::Week => {
            let days = if repeat.unit == RepeatUnit::Week {
                every * 7
            } else {
                every
            };
            markhor_appkit::civil_from_days(
                markhor_appkit::days_from_civil(due.date.y, due.date.m, due.date.d) + days,
            )
        }
        RepeatUnit::Month => {
            let total = due.date.y as i64 * 12 + (due.date.m as i64 - 1) + every;
            let (y, m) = (
                total.div_euclid(12) as i32,
                (total.rem_euclid(12) + 1) as u32,
            );
            markhor_appkit::Date {
                y,
                m,
                d: anchor.min(markhor_appkit::days_in_month(y, m)),
            }
        }
        RepeatUnit::Year => {
            let y = due.date.y + every as i32;
            markhor_appkit::Date {
                y,
                m: due.date.m,
                d: anchor.min(markhor_appkit::days_in_month(y, due.date.m)),
            }
        }
    };
    DateTime { date, ..due }
}

/// Next occurrence after completing `due`: always at least one
/// step (completing early still moves to the following
/// occurrence), then further steps until strictly in the future
/// (an overdue item skips the occurrences it missed).
fn next_occurrence(due: DateTime, repeat: Repeat, now: DateTime) -> DateTime {
    let now_min = markhor_appkit::to_epoch_min(&now);
    let mut next = advance_once(due, repeat);
    // Bounded: daily steps cover ~27 years of overdue backlog.
    for _ in 0..10_000 {
        if markhor_appkit::to_epoch_min(&next) > now_min {
            break;
        }
        next = advance_once(next, repeat);
    }
    next
}

/// Parse an editor tags field: "#work, home urgent" ->
/// ["work", "home", "urgent"]. Lowercased, de-duplicated,
/// only [a-z0-9_-] kept per tag.
fn parse_tags(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.split(|c: char| c == ',' || c.is_whitespace()) {
        let tag: String = raw
            .trim_start_matches('#')
            .to_lowercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        if !tag.is_empty() && !out.contains(&tag) {
            out.push(tag);
        }
    }
    out
}

fn format_tags(tags: &[String]) -> String {
    tags.iter()
        .map(|t| format!("#{}", t))
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Clone, Debug, PartialEq)]
struct Reminder {
    id: String,
    title: String,
    due: Option<DateTime>,
    done: bool,
    notified: bool,
    list: String,
    priority: i64,
    flagged: bool,
    notes: String,
    subtasks: Vec<Subtask>,
    tags: Vec<String>,
    repeat: Option<Repeat>,
    /// Subtask rows shown under this reminder in the list.
    expanded: bool,
}

/// Quick due-date choices (item context menu): today /
/// tomorrow / in a week / none, keeping the existing
/// time of day (09:00 when the item had no due date —
/// the form's default). Pure for tests.
fn quick_due(choice: &str, now: DateTime, existing: Option<DateTime>) -> Option<DateTime> {
    let days = match choice {
        "today" => 0,
        "tomorrow" => 1,
        "week" => 7,
        _ => return None,
    };
    let (h, mi) = existing.map(|d| (d.h, d.mi)).unwrap_or((9, 0));
    let date = markhor_appkit::civil_from_days(
        markhor_appkit::days_from_civil(now.date.y, now.date.m, now.date.d) + days,
    );
    Some(DateTime { date, h, mi, s: 0 })
}

/// Phase 4 (§6.2 natural-language date parsing): split a
/// trailing date phrase off a new reminder's title —
/// "Call Sam tomorrow 9am", "Pay rent in 3 days",
/// "Dentist next friday 18:30", "Standup today 5pm",
/// "Renew passport in a week". Returns the cleaned title
/// and the due time (09:00 when no time is given, matching
/// the form default). No phrase = title unchanged, None.
/// Pure for tests.
fn parse_natural_title(title: &str, now: DateTime) -> (String, Option<DateTime>) {
    let lower = title.to_lowercase();
    let words: Vec<&str> = lower.split_whitespace().collect();
    if words.len() < 2 {
        return (title.to_string(), None);
    }
    // Optional trailing time: "9am", "5pm", "18:30", "9:30am".
    let mut time: Option<(u32, u32)> = None;
    let mut end = words.len();
    if let Some(t) = parse_natural_time(words[end - 1]) {
        time = Some(t);
        end -= 1;
    }
    if end < 2 {
        return (title.to_string(), None);
    }
    let today = markhor_appkit::days_from_civil(now.date.y, now.date.m, now.date.d);
    let weekday = |days: i64| ((days + 4).rem_euclid(7)) as usize; // 0=Sun..6=Sat
    let names = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];
    let mut days: Option<i64> = None;
    let mut phrase_len = 0usize;
    let last = words[end - 1];
    if last == "today" || last == "tonight" {
        days = Some(0); phrase_len = 1;
    } else if last == "tomorrow" {
        days = Some(1); phrase_len = 1;
    } else if end >= 3 && words[end - 3] == "in" && words[end - 1] == "days" {
        if let Ok(n) = words[end - 2].parse::<i64>() {
            if (1..=365).contains(&n) { days = Some(n); phrase_len = 3; }
        }
    } else if end >= 3 && words[end - 3] == "in" && words[end - 2] == "a" && words[end - 1] == "week" {
        days = Some(7); phrase_len = 3;
    } else if end >= 2 && words[end - 2] == "next" {
        if let Some(w) = names.iter().position(|n| *n == last) {
            let mut d = (w as i64 - weekday(today) as i64).rem_euclid(7);
            if d == 0 { d = 7; }
            days = Some(d); phrase_len = 2;
        }
    } else if let Some(w) = names.iter().position(|n| *n == last) {
        let mut d = (w as i64 - weekday(today) as i64).rem_euclid(7);
        if d == 0 { d = 7; }
        days = Some(d); phrase_len = 1;
    }
    let Some(days) = days else { return (title.to_string(), None) };
    let keep = end - phrase_len;
    if keep == 0 {
        return (title.to_string(), None);
    }
    // Rebuild the title from the original words (case kept).
    let orig: Vec<&str> = title.split_whitespace().collect();
    let cleaned = orig[..keep.min(orig.len())].join(" ");
    let (h, mi) = time.unwrap_or((9, 0));
    let date = markhor_appkit::civil_from_days(today + days);
    (cleaned, Some(DateTime { date, h, mi, s: 0 }))
}

fn parse_natural_time(w: &str) -> Option<(u32, u32)> {
    let (body, pm) = if let Some(b) = w.strip_suffix("pm") {
        (b, Some(true))
    } else if let Some(b) = w.strip_suffix("am") {
        (b, Some(false))
    } else {
        (w, None)
    };
    let (h, mi) = match body.split_once(':') {
        Some((h, m)) => (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?),
        None => {
            if pm.is_none() { return None; }
            (body.parse::<u32>().ok()?, 0)
        }
    };
    if mi > 59 { return None; }
    // 13pm / 0pm are not times; accepting them silently
    // scheduled 13:00 / 12:00 for a typo.
    if pm.is_some() && !(1..=12).contains(&h) {
        return None;
    }
    let h = match pm {
        Some(true) if h < 12 => h + 12,
        Some(false) if h == 12 => 0,
        _ => h,
    };
    if h > 23 { return None; }
    Some((h, mi))
}

/// Toggle completion. Completing completes every subtask
/// (macOS behaviour); uncompleting leaves subtasks as they are.
/// Completing a repeating reminder with a due date reschedules
/// the SAME item to the next occurrence (done/notified reset,
/// subtasks reset for the new occurrence) and returns the new
/// due time; otherwise returns None.
fn toggle_reminder(r: &mut Reminder, now: DateTime) -> Option<DateTime> {
    if r.done {
        r.done = false;
        // Re-arm the notification if the due time is still ahead.
        if let Some(due) = r.due {
            if markhor_appkit::to_epoch_min(&due) > markhor_appkit::to_epoch_min(&now) {
                r.notified = false;
            }
        }
        return None;
    }
    for s in r.subtasks.iter_mut() {
        s.done = true;
    }
    if let (Some(repeat), Some(due)) = (r.repeat, r.due) {
        let next = next_occurrence(due, repeat, now);
        r.due = Some(next);
        r.done = false;
        r.notified = false;
        for s in r.subtasks.iter_mut() {
            s.done = false;
        }
        return Some(next);
    }
    r.done = true;
    None
}

fn reminder_from_json(e: &serde_json::Value) -> Reminder {
    let due = match (
        e.get("due_date").and_then(|d| d.as_str()),
        e.get("due_time").and_then(|d| d.as_str()),
    ) {
        (Some(d), Some(t)) => match (parse_date(d), parse_time(t)) {
            (Some(date), Some((h, mi))) => Some(DateTime { date, h, mi, s: 0 }),
            _ => None,
        },
        (Some(d), None) => parse_date(d).map(|date| DateTime {
            date,
            h: 9,
            mi: 0,
            s: 0,
        }),
        _ => None,
    };
    let subtasks = e
        .get("subtasks")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|s| {
                    let title = s.get("title").and_then(|t| t.as_str())?.to_string();
                    if title.is_empty() {
                        return None;
                    }
                    Some(Subtask {
                        id: s
                            .get("id")
                            .and_then(|i| i.as_str())
                            .unwrap_or("")
                            .to_string(),
                        title,
                        done: s.get("done").and_then(|d| d.as_bool()).unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let tags = e
        .get("tags")
        .and_then(|v| v.as_array())
        .map(|arr| {
            parse_tags(
                &arr.iter()
                    .filter_map(|t| t.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap_or_default();
    let repeat = e.get("repeat").and_then(|v| {
        let unit = RepeatUnit::parse(v.get("unit").and_then(|u| u.as_str())?)?;
        let every = v.get("every").and_then(|n| n.as_u64()).unwrap_or(1);
        Some(Repeat {
            // A corrupt every=u32::MAX overflowed the year
            // step (panic in debug, wrap in release).
            every: every.clamp(1, 999) as u32,
            unit,
            anchor_day: v.get("anchor_day").and_then(|n| n.as_u64())
                .map(|n| n.clamp(0, 31) as u32).unwrap_or(0),
        })
    });
    Reminder {
        id: e
            .get("id")
            .and_then(|i| i.as_str())
            .unwrap_or("")
            .to_string(),
        title: e
            .get("title")
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_string(),
        due,
        done: e.get("done").and_then(|d| d.as_bool()).unwrap_or(false),
        notified: e.get("notified").and_then(|d| d.as_bool()).unwrap_or(false),
        list: e
            .get("list")
            .and_then(|t| t.as_str())
            .unwrap_or("Reminders")
            .to_string(),
        priority: e.get("priority").and_then(|p| p.as_i64()).unwrap_or(0),
        flagged: e.get("flagged").and_then(|f| f.as_bool()).unwrap_or(false),
        notes: e
            .get("notes")
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_string(),
        subtasks,
        tags,
        repeat,
        expanded: e.get("expanded").and_then(|x| x.as_bool()).unwrap_or(true),
    }
}

fn reminder_to_json(r: &Reminder) -> serde_json::Value {
    serde_json::json!({
        "id": r.id, "title": r.title,
        "due_date": r.due.map(|d| fmt_date(&d.date)),
        "due_time": r.due.map(|d| fmt_time(d.h, d.mi)),
        "done": r.done, "notified": r.notified, "list": r.list,
        "priority": r.priority, "flagged": r.flagged, "notes": r.notes,
        "subtasks": r.subtasks.iter().map(|s| serde_json::json!({
            "id": s.id, "title": s.title, "done": s.done,
        })).collect::<Vec<_>>(),
        "tags": r.tags,
        "repeat": r.repeat.map(|rep| serde_json::json!({
            "every": rep.every, "unit": rep.unit.as_str(),
            "anchor_day": rep.anchor_day,
        })),
        "expanded": r.expanded,
    })
}

#[derive(Clone, Debug, PartialEq)]
struct RemList {
    name: String,
    colour: String,
}

fn store_path() -> std::path::PathBuf {
    markhor_core::data_dir().join("reminders.json")
}

fn load_store() -> (Vec<RemList>, Vec<Reminder>) {
    let v = markhor_appkit::load_json(&store_path());
    let items: Vec<Reminder> = v
        .get("items")
        .and_then(|e| e.as_array())
        .map(|arr| arr.iter().map(reminder_from_json).collect())
        .unwrap_or_default();
    let mut lists = Vec::new();
    if let Some(arr) = v.get("lists").and_then(|e| e.as_array()) {
        for l in arr {
            let name = l
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or("")
                .to_string();
            if !name.is_empty() {
                lists.push(RemList {
                    name,
                    colour: l
                        .get("colour")
                        .and_then(|c| c.as_str())
                        .unwrap_or("blue")
                        .to_string(),
                });
            }
        }
    }
    // Migrate: lists implied by items (pre-v0.0.17 store).
    for r in &items {
        if !lists.iter().any(|l| l.name == r.list) {
            let colour = SWATCHES[lists.len() % SWATCHES.len()].0.to_string();
            lists.push(RemList {
                name: r.list.clone(),
                colour,
            });
        }
    }
    if lists.is_empty() {
        lists.push(RemList {
            name: "Reminders".into(),
            colour: "blue".into(),
        });
    }
    (lists, items)
}

fn save_store(lists: &[RemList], items: &[Reminder]) {
    let ls: Vec<serde_json::Value> = lists
        .iter()
        .map(|l| serde_json::json!({"name": l.name, "colour": l.colour}))
        .collect();
    let arr: Vec<serde_json::Value> = items.iter().map(reminder_to_json).collect();
    markhor_appkit::save_json(
        &store_path(),
        &serde_json::json!({ "lists": ls, "items": arr }),
    );
}

/// Fire notifications for due, incomplete, not-yet-notified items.
fn fire_due(lists: &[RemList], items: &mut Vec<Reminder>) -> usize {
    let now = markhor_appkit::now_local();
    let now_min = markhor_appkit::to_epoch_min(&now);
    let mut fired = 0;
    for r in items.iter_mut() {
        if r.done || r.notified {
            continue;
        }
        if let Some(due) = r.due {
            if markhor_appkit::to_epoch_min(&due) <= now_min {
                let when = format!("{} {}",
                    markhor_appkit::relative_day_label(&due.date, &now.date).to_lowercase(),
                    fmt_time(due.h, due.mi));
                let body = if r.notes.is_empty() {
                    format!("Due {} · {}", when, r.list)
                } else {
                    format!("Due {} · {}\n{}", when, r.list, r.notes)
                };
                if markhor_appkit::notify("markhor-reminders", &r.title, &body, "gnome-todo") {
                    r.notified = true;
                    fired += 1;
                }
            }
        }
    }
    if fired > 0 {
        save_store(lists, items);
    }
    fired
}

#[derive(Clone, PartialEq)]
enum Filter {
    Today,
    Scheduled,
    Flagged,
    Completed,
    All,
    List(String),
    Tag(String),
}

impl Filter {
    fn title(&self) -> String {
        match self {
            Filter::Today => "Today".into(),
            Filter::Scheduled => "Scheduled".into(),
            Filter::Flagged => "Flagged".into(),
            Filter::Completed => "Completed".into(),
            Filter::All => "All".into(),
            Filter::List(n) => n.clone(),
            Filter::Tag(n) => format!("#{}", n),
        }
    }
    fn id(&self) -> String {
        match self {
            Filter::Today => "today".into(),
            Filter::Scheduled => "scheduled".into(),
            Filter::Flagged => "flagged".into(),
            Filter::Completed => "completed".into(),
            Filter::All => "all".into(),
            Filter::List(n) => format!("list:{}", n),
            Filter::Tag(n) => format!("tag:{}", n),
        }
    }
}

/// r300fix3 (owner: modal too large/stretched): the
/// sheet is capped at 520 px wide however wide the
/// window/list pane is, shrinking responsively to an
/// 8 px margin on narrow windows. The form layout is
/// measured at this capped width (see
/// reminders_layout_pw), so fields reflow/stack inside
/// the sheet instead of stretching with the pane.
const MODAL_MAX_W: i32 = 520;

/// Form content width inside the capped sheet
/// (sheet width less the 12 px padding each side).
fn modal_form_pw(w: i32) -> i32 {
    (MODAL_MAX_W.min(w - 16) - 24).max(40)
}

/// Modal sheet geometry: centred in the WHOLE window
/// (batch C — pane-anchored read as inline), width
/// capped by modal_form_pw. `pw` is that capped form
/// width, NOT the list-pane width. Returns
/// (sheet_x, sheet_y, sheet_w, sheet_h, dx, dy) where
/// (dx, dy) translates the measured form layout
/// into the sheet; hits are offset back by the same.
fn modal_sheet_geom(w: i32, h: i32, px: i32, pw: i32, form_h: i32)
    -> (i32, i32, i32, i32, i32, i32) {
    let sheet_w = pw + 24;
    let sheet_h = form_h + 36; // r300fix5: 16 above header Cancel
    let sheet_x = ((w - sheet_w) / 2).max(8);
    let sheet_y = ((h - sheet_h) / 2).max(8);
    (sheet_x, sheet_y, sheet_w, sheet_h,
     sheet_x - (px - 12), sheet_y - (h - form_h - 28))
}

struct Rem {
    conn: markhor_appkit::Conn,
    win: Window,
    w: i32,
    h: i32,
    theme: LiveTheme,
    icons: markhor_render::IconCache,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    scroll: i32,
    /// v0.0.72 reminders-list scrollbar thumb drag:
    /// (grab offset, track_y, track_h, thumb_h, max_off),
    /// plus the last scroll instant for the
    /// scrollbar_visibility=when-scrolling token.
    sb_drag: Option<(i32, i32, i32, i32, i32)>,
    /// v0.0.166 sidebar (My Lists + Tags) scroll offset
    /// in px and its scrollbar thumb drag, same tuple
    /// shape as sb_drag.
    side_scroll: i32,
    side_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_scroll: std::time::Instant,
    lists: Vec<RemList>,
    items: Vec<Reminder>,
    filter: Filter,
    selected: Option<String>,
    query: Field,
    f_title: Field,
    f_notes: Field,
    f_date: Field,
    f_time: Field,
    f_list: String,
    f_priority: i64,
    f_flagged: bool,
    f_tags: Field,
    f_subtask: Field,
    /// Editor repeat cycle: 0 none, else RepeatUnit::cycle_index.
    f_repeat_unit: u8,
    f_repeat_every: u32,
    focus: u8, // 0 none 1 title 2 notes 3 date 4 time 5 search 6 tags 7 subtask
    /// r300fix batch3 (owner: new reminder opens in a
    /// modal/page, not inline in the list): the editor
    /// form is a modal sheet over a scrim; closed, the
    /// list owns the full height with a New Reminder bar.
    editor_open: bool,
    status: String,
    last_check: std::time::Instant,
    menu: markhor_appkit::ContextMenu,
    clip: markhor_appkit::Clipboard,
    menu_id: Option<String>,
    menu_list: Option<String>,
    dialog: Option<Dialog>,
    picker: Option<(markhor_appkit::Picker, &'static str)>,
    scene: markhor_render::scene::Scene,
    hits_painted: bool,
    // v0.0.164 last logged form/Add geometry lines.
    lines_log: Vec<String>,
}

/// v0.0.72 reminders-list scrollbar. Audit: the main list
/// offset was wheel-only (ButtonPress detail 4/5, +-3 rows,
/// clamped only at the top — scrolling down ran past the
/// end into a blank list) with no painted thumb, no thumb
/// drag and no track click. Every other list got this in
/// v0.0.65-v0.0.71; the Reminders list is next. The offset
/// stays in row units (the draw loop skips that many
/// reminders), so the shared appkit scrollbar math runs
/// with view = visible rows and max = hidden rows; the
/// track spans the list viewport. One geometry helper
/// shared by painting and the press hit-test.
const LIST_TOP: i32 = 58;
fn list_top(m: &markhor_theme::Metrics) -> i32 { LIST_TOP + (m.font_size-11.0).max(0.0) as i32 * 2 }
fn list_row_pitch(m: &markhor_theme::Metrics) -> i32 { m.large_row_height }
#[cfg_attr(not(test), allow(dead_code))] // exercised by unit tests
const LIST_FORM_H: i32 = 268;
/// Add/Update row offset inside the editor form at the
/// base height; the painted button and the
/// REMINDERS_LINES log share the layout below.
#[cfg_attr(not(test), allow(dead_code))] // exercised by unit tests
const FORM_ADD_Y: i32 = 228;

/// v0.0.165: measured label ink widths (ceil px) for
/// every fixed label on the sidebar/form surfaces,
/// worst case per control (Repeat: Monthly, Priority:
/// Medium !!, Every: 12, Flagged, Update) so cycling a
/// control never reflows the form or ellipsises its
/// label. User data (list names, status with a list
/// name in it) is measured as-is and may still
/// ellipsise when it alone exceeds the pane.
#[derive(Clone, Copy, Default)]
struct LabelNeeds {
    tile: i32,
    my_lists: i32,
    add_list: i32,
    repeat: i32,
    every: i32,
    tags_ph: i32,
    due: i32,
    date: i32,
    time: i32,
    list: i32,
    priority: i32,
    flagged: i32,
    subtask_btn: i32,
    subtask_ph: i32,
    update: i32,
    delete: i32,
    new: i32,
    status: i32,
    status_line_h: i32,
}

fn measure_needs(
    ctx: &cairo::Context,
    m: &markhor_theme::Metrics,
    list_name: &str,
    status: &str,
) -> LabelNeeds {
    let ink = |size: f64, weight: markhor_render::Weight, s: &str| {
        markhor_render::text_size(ctx, &m.font_family, size, weight, s).0.ceil() as i32
    };
    let base = |s: &str| ink(m.font_size, markhor_render::Weight::Normal, s);
    LabelNeeds {
        tile: ["Today", "Scheduled", "Flagged", "Completed", "All"]
            .iter()
            .map(|s| ink(m.small_font_size, markhor_render::Weight::Normal, s))
            .max()
            .unwrap_or(0),
        my_lists: ink(m.small_font_size, markhor_render::Weight::Semibold, "My Lists"),
        add_list: base("Add List"),
        repeat: [
            "Repeat: None",
            "Repeat: Daily",
            "Repeat: Weekly",
            "Repeat: Monthly",
            "Repeat: Yearly",
        ]
        .iter()
        .map(|s| base(s))
        .max()
        .unwrap_or(0),
        every: base("Every: 12"),
        tags_ph: base("Tags: #work, #home"),
        due: base("Due"),
        date: base("YYYY-MM-DD"),
        time: base("HH:MM").max(base("23:59")),
        list: base(list_name),
        priority: [
            "Priority: None",
            "Priority: Low !",
            "Priority: Medium !!",
            "Priority: High !!!",
        ]
        .iter()
        .map(|s| base(s))
        .max()
        .unwrap_or(0),
        flagged: base("Flagged"),
        subtask_btn: base("Add Subtask"),
        subtask_ph: base("Add subtask"),
        update: base("Update"),
        delete: base("Delete"),
        new: base("New"),
        status: if status.is_empty() {
            0
        } else {
            ink(m.small_font_size, markhor_render::Weight::Normal, status)
        },
        status_line_h: markhor_render::text_size(
            ctx,
            &m.font_family,
            m.small_font_size,
            markhor_render::Weight::Normal,
            "Ag",
        )
        .1
        .ceil() as i32,
    }
}

/// v0.0.165 layout: sidebar, tiles and every form row
/// sized from the measured labels above (the v0.0.162
/// sized-to-labels / stack-when-it-cannot-fit pattern).
/// At the default text size every control keeps its
/// old geometry except the date field, which widens
/// enough for its YYYY-MM-DD placeholder (it
/// ellipsised even at the default size) and the status
/// text, which now sits beside the Add button instead
/// of past a fixed offset. At font_size 17 the tile
/// inset yields to the selection_padding_x token and
/// the sidebar widens for the tile labels; form
/// buttons/fields widen for their worst-case labels;
/// rows that still cannot fit the pane (narrow
/// window) stack, growing the form upward so the Add
/// row stays anchored to the window bottom.
#[derive(Clone, Copy)]
struct RemLayout {
    sw: i32,
    tile_w: i32,
    tile_inset: i32,
    add_list_x: i32,
    add_list_w: i32,
    px: i32,
    pw: i32,
    form_h: i32,
    tags_y: i32,
    tags_w: i32,
    repeat_x: i32,
    repeat_y: i32,
    repeat_w: i32,
    every_x: i32,
    every_y: i32,
    every_w: i32,
    due_y: i32,
    date_x: i32,
    date_w: i32,
    time_x: i32,
    time_y: i32,
    time_w: i32,
    dot_cx: i32,
    list_x: i32,
    list_y: i32,
    list_w: i32,
    prio_y: i32,
    prio_w: i32,
    flag_x: i32,
    flag_y: i32,
    flag_w: i32,
    subtask_y: i32,
    subtask_field_w: i32,
    subtask_btn_x: i32,
    subtask_btn_y: i32,
    subtask_btn_w: i32,
    status_row: bool,
    status_x: i32,
    status_y: i32,
    status_w: i32,
    add_y: i32,
    add_w: i32,
    delete_x: i32,
    delete_w: i32,
    new_x: i32,
    new_w: i32,
    delnew_y: i32,
    tile_slack: i32,
    min_slack: i32,
}

fn reminders_layout(
    m: &markhor_theme::Metrics,
    w: i32,
    needs: &LabelNeeds,
    selected: bool,
) -> RemLayout {
    reminders_layout_pw(m, w, needs, selected, None)
}

/// reminders_layout with the form width parameterised:
/// `form_pw` caps the editor form (modal sheet,
/// r300fix3) while the sidebar geometry still follows
/// the window. Rows reflow/stack at the capped width
/// exactly as they do in a narrow pane.
fn reminders_layout_pw(
    m: &markhor_theme::Metrics,
    w: i32,
    needs: &LabelNeeds,
    selected: bool,
    form_pw: Option<i32>,
) -> RemLayout {
    let gap = m.spacing_sm.max(0);
    // Buttons: measured label + spacing_sm insets (the
    // button label pad yields to spacing_sm, v0.0.160),
    // never narrower than the old fixed width.
    let btn = |ink: i32, old: i32| old.max(ink + 2 * gap);
    // Sidebar: tile labels fit the old 14 px inset box
    // at the default size; larger text yields the inset
    // to selection_padding_x and widens the sidebar.
    let old_tile_w = (m.reminders_sidebar_width - 38) / 2;
    let (tile_inset, tile_need) = if needs.tile <= old_tile_w - 28 {
        (14, old_tile_w)
    } else {
        let inset = m.selection_padding_x.max(0);
        (inset, needs.tile + 2 * inset)
    };
    let add_list_w = btn(needs.add_list, 82);
    let sw_need = (38 + 2 * tile_need)
        .max(16 + needs.my_lists + gap + add_list_w + 14);
    let sw = m
        .reminders_sidebar_width
        .max(sw_need)
        .min(m.sidebar_max_width.max(m.reminders_sidebar_width))
        .min((w - 248).max(160));
    let tile_w = (sw - 38) / 2;
    let px = sw + m.spacing_xl;
    let pw = match form_pw {
        Some(cap) => cap.max(40),
        None => (w - px - m.spacing_xl).max(80),
    };
    // Form rows advance 34 (field_height 28 + 6 gap, the
    // old offsets); stacked rows insert whole advances
    // and the form grows by the same amount.
    // S13-115: advance was fixed 34 while fields grow to
    // 37+ at large text, so every form row overlapped.
    let advance = m.field_height + 6;
    let mut y = 24 + (m.font_size-11.0).max(0.0) as i32 + 2 * advance;
    let repeat_w = btn(needs.repeat, 150);
    let every_w = btn(needs.every, 96);
    let tags_need = needs.tags_ph + 2 * m.row_padding_x.max(0);
    let (tags_y, tags_w, repeat_x, repeat_y, every_x, every_y);
    if tags_need + gap + repeat_w + gap + every_w <= pw {
        tags_y = y;
        tags_w = pw - repeat_w - every_w - 2 * gap;
        repeat_x = tags_w + gap;
        repeat_y = y + 1;
        every_x = repeat_x + repeat_w + gap;
        every_y = y + 1;
        y += advance;
    } else {
        tags_y = y;
        tags_w = pw;
        y += advance;
        repeat_x = 0;
        repeat_y = y + 1;
        if repeat_w + gap + every_w <= pw {
            every_x = repeat_w + gap;
            every_y = y + 1;
            y += advance;
        } else {
            every_x = 0;
            every_y = y + advance + 1;
            y += 2 * advance;
        }
    }
    // Due row: label, date and time fields sized for
    // their placeholder/value ink plus field insets and
    // a caret margin, list button for the current list.
    let due_y = y;
    let date_x = 40.max(needs.due + gap);
    // R117: +26 picker-button reserve — the ▾ button
    // overlays the field's right end and clipped the
    // placeholder/value ("YYYY-MM-▾", "09:0▾" in sweep).
    let date_w = 146.max(needs.date + 2 * m.row_padding_x.max(0) + m.spacing_xs.max(0) + 26);
    let time_w = 102.max(needs.time + 2 * m.row_padding_x.max(0) + m.spacing_xs.max(0) + 26);
    let list_w = btn(needs.list, 140);
    let (time_x, time_y, dot_cx, list_x, list_y);
    if date_x + date_w + gap + time_w + 28 + list_w <= pw {
        time_x = date_x + date_w + gap;
        time_y = y;
        dot_cx = time_x + time_w + 14;
        list_x = dot_cx + 14;
        list_y = y + 1;
        y += advance;
    } else if date_x + date_w + gap + time_w <= pw {
        // List button wraps to its own row.
        time_x = date_x + date_w + gap;
        time_y = y;
        y += advance;
        dot_cx = 14;
        list_x = 28;
        list_y = y + 1;
        y += advance;
    } else {
        // Time + list share the second row.
        y += advance;
        time_x = 0;
        time_y = y;
        dot_cx = time_w + 14;
        list_x = dot_cx + 14;
        list_y = y + 1;
        y += advance;
    }
    let list_w = list_w.min((pw - list_x).max(40));
    let prio_y = y;
    let prio_w = btn(needs.priority, 170);
    let flag_w = btn(needs.flagged, 110);
    let (flag_x, flag_y);
    if prio_w + gap + flag_w <= pw {
        flag_x = prio_w + gap;
        flag_y = y;
        y += advance;
    } else {
        flag_x = 0;
        flag_y = y + advance;
        y += 2 * advance;
    }
    let subtask_y = y;
    let subtask_btn_w = btn(needs.subtask_btn, 110);
    let subtask_need = needs.subtask_ph + 2 * m.row_padding_x.max(0);
    let (subtask_field_w, subtask_btn_x, subtask_btn_y);
    if subtask_need + gap + subtask_btn_w <= pw {
        subtask_field_w = pw - subtask_btn_w - gap;
        subtask_btn_x = subtask_field_w + gap;
        subtask_btn_y = y + 1;
        y += advance;
    } else {
        subtask_field_w = pw;
        subtask_btn_x = 0;
        subtask_btn_y = y + advance + 1;
        y += 2 * advance;
    }
    // Add row (+ Delete/New when editing); a status
    // that cannot sit beside it gets its own wrapped
    // row above, sized by its measured line height.
    let add_w = btn(needs.update, 120);
    let delete_w = btn(needs.delete, 90);
    let new_w = btn(needs.new, 90);
    let inline_end = add_w + 10 + delete_w + gap + new_w;
    let delnew_stack = selected && inline_end > pw;
    let add_row_end = if selected && !delnew_stack {
        inline_end
    } else {
        add_w
    };
    let (status_row, status_x, status_y, status_w);
    if needs.status > 0 && add_row_end + m.spacing_md.max(0) + needs.status > pw {
        status_row = true;
        status_x = 0;
        status_y = y;
        status_w = pw;
        let lines = (needs.status + pw - 1) / pw;
        y += advance.max(lines * needs.status_line_h.max(1));
    } else {
        status_row = false;
        status_x = add_row_end + m.spacing_md.max(0);
        status_y = y;
        status_w = (pw - status_x).max(0);
    }
    let add_y = y;
    let (delete_x, new_x, delnew_y);
    if delnew_stack {
        delete_x = 0;
        new_x = delete_w + gap;
        delnew_y = y + advance;
        y += 2 * advance;
    } else {
        delete_x = add_w + 10;
        new_x = delete_x + delete_w + gap;
        delnew_y = y;
        y += advance;
    }
    let form_h = y - advance + m.button_height + 14;
    let tile_slack = tile_w - 2 * tile_inset - needs.tile;
    let status_slack = if needs.status == 0 || status_row {
        0
    } else {
        status_w - needs.status
    };
    let min_slack = [
        tile_slack,
        add_list_w - 2 * gap - needs.add_list,
        repeat_w - 2 * gap - needs.repeat,
        every_w - 2 * gap - needs.every,
        tags_w - tags_need,
        date_w - (needs.date + 2 * m.row_padding_x.max(0) + 26),
        time_w - (needs.time + 2 * m.row_padding_x.max(0) + 26),
        list_w - 2 * gap - needs.list,
        prio_w - 2 * gap - needs.priority,
        flag_w - 2 * gap - needs.flagged,
        subtask_btn_w - 2 * gap - needs.subtask_btn,
        subtask_field_w - subtask_need,
        add_w - 2 * gap - needs.update,
        status_slack,
        pw - (every_x + every_w),
        pw - (list_x + list_w),
        pw - (flag_x + flag_w),
        pw - (subtask_btn_x + subtask_btn_w),
    ]
    .into_iter()
    .min()
    .unwrap_or(0);
    RemLayout {
        sw,
        tile_w,
        tile_inset,
        add_list_x: sw - 14 - add_list_w,
        add_list_w,
        px,
        pw,
        form_h,
        tags_y,
        tags_w,
        repeat_x,
        repeat_y,
        repeat_w,
        every_x,
        every_y,
        every_w,
        due_y,
        date_x,
        date_w,
        time_x,
        time_y,
        time_w,
        dot_cx,
        list_x,
        list_y,
        list_w,
        prio_y,
        prio_w,
        flag_x,
        flag_y,
        flag_w,
        subtask_y,
        subtask_field_w,
        subtask_btn_x,
        subtask_btn_y,
        subtask_btn_w,
        status_row,
        status_x,
        status_y: if status_row { status_y } else { add_y },
        status_w,
        add_y,
        add_w,
        delete_x,
        delete_w,
        new_x,
        new_w,
        delnew_y,
        tile_slack,
        min_slack,
    }
}

/// v0.0.164: work-area-aware default geometry. The old
/// fixed 110,70,900,620 put the window bottom at 690 on
/// a 1280x720 screen — past the Dock top (640), so the
/// Add button (form bottom row) sat partly under the
/// Dock in the owner's everything-video. The preferred
/// size/position are unchanged on roomy screens; on
/// shorter ones height and y are capped by the same
/// token math the WM work area uses: panel + titlebar
/// above, Dock band below (dock icon clamped to the
/// dock min/max tokens + padding + dot row + bottom
/// margin + spacing_md breathing room; an autohide
/// Dock reserves nothing). dock_icon/autohide come
/// from the user's dock.toml, exactly as markhor-wm reads
/// them, so a bigger Dock shrinks the default window
/// instead of covering its Add button.
fn default_geometry(
    screen_w: i32,
    screen_h: i32,
    m: &markhor_theme::Metrics,
    dock_icon: Option<i32>,
    dock_autohide: bool,
) -> (i32, i32, i32, i32) {
    let reserve = if dock_autohide {
        0
    } else {
        dock_icon
            .unwrap_or(m.dock_icon_size)
            .clamp(m.dock_min_icon, m.dock_max_icon)
            + 2 * m.dock_padding
            + 10
            + m.dock_bottom_margin
            + m.spacing_md
    };
    let avail_h = screen_h - m.panel_height - m.titlebar_height - reserve;
    let h = 620.min(avail_h).max(1);
    let top = m.panel_height + m.titlebar_height;
    let y = 70.min(screen_h - reserve - h).max(top);
    let w = 900.min(screen_w - 2 * m.spacing_lg).max(1);
    let x = 110.min(screen_w - m.spacing_lg - w).max(m.spacing_lg);
    (x, y, w, h)
}

/// Rows the draw loop paints whole: rows start at
/// LIST_TOP and stop before a row card (iy-5, 52 tall)
/// would cross into the editor form. v0.0.165: the
/// form height is layout-driven (stacked rows grow
/// it), and a half-obscured row under the form is no
/// longer painted. Expanded subtask rows (32 px each,
/// only while a reminder is expanded) can shift this
/// by a row at some heights; the offset clamp still
/// keeps the last reminder reachable because subtasks
/// belong to rows that scroll past.
fn list_visible_rows(h: i32, m: &markhor_theme::Metrics, form_h: i32) -> i32 {
    let room = h - form_h - 8 - (list_top(m) + 47 + (m.font_size-11.0).max(0.0) as i32);
    if room < 0 {
        0
    } else {
        room / list_row_pitch(&m) + 1
    }
}

#[derive(Clone, Copy)]
struct ListScrollbar {
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    max_off: i32,
    page: i32,
}

fn list_scrollbar(w: i32, h: i32, total: usize, off: i32, m: &markhor_theme::Metrics, form_h: i32) -> Option<ListScrollbar> {
    let visible = list_visible_rows(h, &m, form_h);
    let max_off = total as i32 - visible;
    // Track spans the list viewport: first row card top
    // (LIST_TOP - 5) down to the editor form node top
    // (form height + separator gap).
    let track_y = list_top(m) - 5;
    let track_h = h - form_h - 8 - track_y;
    if visible <= 0 || max_off <= 0 || track_h <= 0 {
        return None;
    }
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        track_y, track_h, visible, max_off, off.clamp(0, max_off));
    // Thumb painted 6 px wide at the window's right edge,
    // in the spacing_xl gutter clear of the row hits.
    Some(ListScrollbar {
        track_x: w - 10, track_y, track_h, thumb_y, thumb_h,
        max_off, page: visible,
    })
}

/// v0.0.166 sidebar scroll: with many lists/tags the
/// rows past the window bottom were simply omitted
/// (v0.0.165 deferred) — unreachable by any input. The
/// My Lists header + Add List button stay fixed under
/// the smart tiles; the list rows and the whole Tags
/// section below scroll in px (the v0.0.108 Music queue
/// pattern: clipped to the viewport, shared appkit
/// scrollbar math, gutter thumb per
/// scrollbar_visibility, thumb drag, track click per
/// scrollbar_click, wheel over the sidebar, clamped at
/// both ends, creating a list reveals it, the
/// retained-scene fingerprint carries the offset).
/// Row pitch is the sidebar_row_height token plus the
/// spacing_xs gap (32+4 at defaults, the old pitch).
fn sidebar_pitch(m: &markhor_theme::Metrics) -> i32 {
    m.sidebar_row_height + m.spacing_xs.max(0)
}
/// First list row top: search field, three tile rows,
/// the My Lists header row (the painted offsets).
const SIDEBAR_ROWS_TOP: i32 = 56 + 74 * 3 + 10 + 26;
/// Tags section header block above its rows.
const SIDEBAR_TAGS_HEADER_H: i32 = 10 + 26;

#[derive(Clone, Copy)]
struct SidebarGeom {
    top: i32,
    view_h: i32,
    content_h: i32,
    max_off: i32,
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    page: i32,
}

fn sidebar_geom(
    sw: i32,
    h: i32,
    n_lists: usize,
    n_tags: usize,
    off: i32,
    m: &markhor_theme::Metrics,
) -> SidebarGeom {
    let top = SIDEBAR_ROWS_TOP;
    let view_h = (h - top - m.spacing_sm.max(0)).max(0);
    let content_h = n_lists as i32 * sidebar_pitch(m)
        + if n_tags > 0 {
            SIDEBAR_TAGS_HEADER_H + n_tags as i32 * sidebar_pitch(m)
        } else {
            0
        };
    let max_off = (content_h - view_h).max(0);
    let (thumb_y, thumb_h) = if max_off > 0 && view_h > 0 {
        markhor_appkit::scrollbar_thumb(top, view_h, view_h, max_off, off.clamp(0, max_off))
    } else {
        (top, 0)
    };
    SidebarGeom {
        top,
        view_h,
        content_h,
        max_off,
        // Thumb painted 6 px wide at the sidebar's right
        // edge, clear of the count boxes (they end 14 px
        // from the edge), like the other gutter thumbs.
        track_x: sw - 10,
        track_y: top,
        track_h: view_h,
        thumb_y,
        thumb_h,
        page: view_h,
    }
}

/// Offset that reveals list row `idx` (creating a list
/// appends it past the fold when many lists exist):
/// scrolls the minimum amount, clamped.
fn sidebar_reveal_list(
    idx: usize,
    n_lists: usize,
    n_tags: usize,
    h: i32,
    off: i32,
    m: &markhor_theme::Metrics,
) -> i32 {
    let g = sidebar_geom(0, h, n_lists, n_tags, off, m);
    let row_top = idx as i32 * sidebar_pitch(m);
    let row_bottom = row_top + m.sidebar_row_height;
    let mut next = off.clamp(0, g.max_off);
    if row_top < next {
        next = row_top;
    } else if row_bottom > next + g.view_h {
        next = row_bottom - g.view_h;
    }
    next.clamp(0, g.max_off)
}

impl Rem {
    /// v0.0.165 measured layout for the current state
    /// (see reminders_layout). Painting measures on its
    /// own context; scene bounds / hit geometry measure
    /// on a 1x1 surface — pango advances agree.
    fn layout_with(&self, ctx: &cairo::Context, m: &markhor_theme::Metrics) -> RemLayout {
        let needs = measure_needs(ctx, m, &self.f_list, &self.status);
        reminders_layout(m, self.w, &needs, self.selected.is_some())
    }

    fn layout(&self, m: &markhor_theme::Metrics) -> RemLayout {
        let surf = cairo::ImageSurface::create(cairo::Format::ARgb32, 1, 1).unwrap();
        let ctx = cairo::Context::new(&surf).unwrap();
        self.layout_with(&ctx, m)
    }

    /// Editor form layout at the capped modal width
    /// (r300fix3); sidebar fields still follow the
    /// window, only the form rows use the capped pw.
    fn layout_capped_with(&self, ctx: &cairo::Context, m: &markhor_theme::Metrics) -> RemLayout {
        let needs = measure_needs(ctx, m, &self.f_list, &self.status);
        reminders_layout_pw(m, self.w, &needs, self.selected.is_some(),
            Some(modal_form_pw(self.w)))
    }

    fn layout_capped(&self, m: &markhor_theme::Metrics) -> RemLayout {
        let surf = cairo::ImageSurface::create(cairo::Format::ARgb32, 1, 1).unwrap();
        let ctx = cairo::Context::new(&surf).unwrap();
        self.layout_capped_with(&ctx, m)
    }

    fn scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.sb_drag.is_some()
                    || self.side_sb_drag.is_some()
                    || self.last_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.72 reminders-list scrollbar press: thumb press
    /// drags (grab offset preserved, no jump), track click
    /// pages/jumps per scrollbar_click, only while shown,
    /// checked before the reminder row hits. A modal dialog
    /// owns the whole window, so no scrollbar press then.
    fn list_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if self.dialog.is_some() {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.scrollbar_shown(&m) {
            return false;
        }
        let form_h = if self.editor_open { 0 } else { 64 };
        let Some(sb) = list_scrollbar(
            self.w, self.h, self.visible().len(), self.scroll, &m, form_h)
        else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= self.w
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("REMINDERS_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.scroll = next;
            println!("REMINDERS_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    /// v0.0.166 sidebar scrollbar press: same contract
    /// as list_scrollbar_press (thumb drag with grab
    /// offset, track click per scrollbar_click, only
    /// while shown, before the row hits, never under a
    /// modal dialog).
    fn sidebar_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if self.dialog.is_some() {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.scrollbar_shown(&m) {
            return false;
        }
        let sw = self.layout(&m).sw;
        let g = sidebar_geom(
            sw, self.h, self.lists.len(), self.all_tags().len(), self.side_scroll, &m);
        if g.max_off <= 0
            || x < g.track_x - m.spacing_xs
            || x >= sw
            || y < g.track_y || y >= g.track_y + g.track_h {
            return false;
        }
        self.last_scroll = std::time::Instant::now();
        if y >= g.thumb_y && y < g.thumb_y + g.thumb_h {
            self.side_sb_drag =
                Some((y - g.thumb_y, g.track_y, g.track_h, g.thumb_h, g.max_off));
            println!("REMINDERS_SIDE_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.side_scroll.clamp(0, g.max_off), g.max_off, y - g.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, g.track_y, g.track_h,
                self.side_scroll.clamp(0, g.max_off), g.max_off, g.page,
                m.scrollbar_click == "position");
            self.side_scroll = next;
            println!("REMINDERS_SIDE_SB_TRACK offset={} max={}", next, g.max_off);
        }
        self.draw();
        true
    }

    /// Scroll the sidebar by `delta` px, clamped; logs
    /// the offset so proofs can assert reachability.
    fn sidebar_scroll_by(&mut self, delta: i32) {
        let m = self.theme.metrics.clone();
        let g = sidebar_geom(
            self.layout(&m).sw, self.h, self.lists.len(),
            self.all_tags().len(), self.side_scroll, &m);
        self.side_scroll = (self.side_scroll + delta).clamp(0, g.max_off);
        self.last_scroll = std::time::Instant::now();
        println!("REMINDERS_SIDE_SCROLL offset={} max={}", self.side_scroll, g.max_off);
    }

    fn save(&self) {
        save_store(&self.lists, &self.items);
    }

    fn list_colour(&self, name: &str) -> markhor_theme::Rgba {
        markhor_theme::Rgba::rgb(self.list_colour_hex(name))
    }

    /// Hex twin, for text-bearing fills that need
    /// `markhor_theme::filled_pair` (deepened fill + ink).
    fn list_colour_hex(&self, name: &str) -> &'static str {
        let c = self
            .lists
            .iter()
            .find(|l| l.name == name)
            .map(|l| l.colour.as_str())
            .unwrap_or("blue");
        swatch_hex(c)
    }

    fn matches_filter(&self, r: &Reminder) -> bool {
        let today = markhor_appkit::now_local().date;
        match &self.filter {
            Filter::Today => !r.done && r.due.map(|d| d.date <= today).unwrap_or(false),
            Filter::Scheduled => !r.done && r.due.is_some(),
            Filter::Flagged => !r.done && r.flagged,
            Filter::Completed => r.done,
            Filter::All => true,
            Filter::List(n) => &r.list == n,
            // Tag view shows completed items too (sorted last).
            Filter::Tag(n) => r.tags.iter().any(|t| t == n),
        }
    }

    /// Distinct tags across all reminders, sorted, with counts.
    fn all_tags(&self) -> Vec<(String, usize)> {
        let mut tags: Vec<(String, usize)> = Vec::new();
        for r in &self.items {
            for t in &r.tags {
                match tags.iter_mut().find(|(n, _)| n == t) {
                    Some((_, c)) => *c += 1,
                    None => tags.push((t.clone(), 1)),
                }
            }
        }
        tags.sort();
        tags
    }

    fn visible(&self) -> Vec<Reminder> {
        let q = self.query.text.trim().to_lowercase();
        let mut out: Vec<Reminder> = self
            .items
            .iter()
            .filter(|r| {
                (q.is_empty() && self.matches_filter(r))
                    || (!q.is_empty()
                        && markhor_core::multi_term_match(
                            &[&r.title, &r.notes, &r.tags.join(" "),
                              &r.subtasks.iter().map(|s| s.title.as_str())
                                  .collect::<Vec<_>>().join(" ")],
                            &q))
            })
            .cloned()
            .collect();
        out.sort_by(|a, b| {
            a.done
                .cmp(&b.done)
                .then(b.priority.cmp(&a.priority))
                .then(match (a.due, b.due) {
                    (Some(x), Some(y)) => {
                        markhor_appkit::to_epoch_min(&x).cmp(&markhor_appkit::to_epoch_min(&y))
                    }
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                })
                .then(a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        });
        out
    }

    fn clear_form(&mut self) {
        self.selected = None;
        self.f_title.set("");
        self.f_notes.set("");
        self.f_date.set("");
        self.f_time.set("09:00");
        self.f_priority = 0;
        self.f_flagged = false;
        self.f_tags.set("");
        self.f_subtask.set("");
        self.f_repeat_unit = 0;
        self.f_repeat_every = 1;
        self.f_list = match &self.filter {
            Filter::List(n) => n.clone(),
            _ => self
                .lists
                .first()
                .map(|l| l.name.clone())
                .unwrap_or_else(|| "Reminders".into()),
        };
    }

    fn load_form(&mut self, r: &Reminder) {
        self.selected = Some(r.id.clone());
        self.f_title.set(&r.title);
        self.f_notes.set(&r.notes);
        self.f_date
            .set(&r.due.map(|d| fmt_date(&d.date)).unwrap_or_default());
        self.f_time.set(
            &r.due
                .map(|d| fmt_time(d.h, d.mi))
                .unwrap_or_else(|| "09:00".into()),
        );
        self.f_list = r.list.clone();
        self.f_priority = r.priority;
        self.f_flagged = r.flagged;
        self.f_tags.set(&format_tags(&r.tags));
        self.f_subtask.set("");
        self.f_repeat_unit = r.repeat.map(|rep| rep.unit.cycle_index()).unwrap_or(0);
        self.f_repeat_every = r.repeat.map(|rep| rep.every).unwrap_or(1);
    }

    fn form_repeat(&self) -> Option<Repeat> {
        RepeatUnit::from_cycle_index(self.f_repeat_unit).map(|unit| Repeat {
            every: self.f_repeat_every.max(1),
            unit,
            anchor_day: 0, // set from the due date in commit
        })
    }

    fn commit(&mut self) {
        if self.f_title.text.trim().is_empty() {
            self.status = "Give the reminder a title first".into();
            return;
        }
        // Phase 4: natural-language date in a NEW reminder's
        // title ("Call Sam tomorrow 9am") when the date field
        // is empty; the phrase is stripped from the title.
        let mut natural_title: Option<String> = None;
        let due = if self.f_date.text.trim().is_empty() && self.selected.is_none() {
            let (cleaned, due) = parse_natural_title(
                self.f_title.text.trim(),
                markhor_appkit::now_local(),
            );
            if due.is_some() {
                natural_title = Some(cleaned);
            }
            due
        } else if self.f_date.text.trim().is_empty() {
            None
        } else {
            match (
                parse_date(self.f_date.text.trim()),
                parse_time(self.f_time.text.trim()),
            ) {
                (Some(date), Some((h, mi))) => Some(DateTime { date, h, mi, s: 0 }),
                _ => {
                    self.status = "Due date must be YYYY-MM-DD and time HH:MM".into();
                    return;
                }
            }
        };
        let tags = parse_tags(&self.f_tags.text);
        let mut repeat = self.form_repeat();
        if let (Some(rep), Some(d)) = (&mut repeat, due) {
            // Preserve an existing anchor when the due date
            // is unchanged (editing a clamped Feb 28 must
            // not re-anchor a Jan-31 monthly to the 28th).
            let existing = self.selected.as_ref()
                .and_then(|id| self.items.iter().find(|r| &r.id == id));
            rep.anchor_day = match existing {
                Some(r) if r.due == due && r.repeat.map(|x| x.anchor_day).unwrap_or(0) > 0 =>
                    r.repeat.unwrap().anchor_day,
                _ => d.date.d,
            };
        }
        if repeat.is_some() && due.is_none() {
            self.status = "Repeat needs a due date".into();
            return;
        }
        // Normalise the field to the parsed tags.
        self.f_tags.set(&format_tags(&tags));
        if let Some(id) = self.selected.clone() {
            if let Some(r) = self.items.iter_mut().find(|r| r.id == id) {
                r.title = self.f_title.text.trim().to_string();
                r.notes = self.f_notes.text.trim().to_string();
                r.list = self.f_list.clone();
                r.priority = self.f_priority;
                r.flagged = self.f_flagged;
                r.tags = tags;
                r.repeat = repeat;
                if r.due != due {
                    r.due = due;
                    r.notified = false;
                }
            }
            self.status = "Reminder updated".into();
            println!(
                "REMINDERS_TAGS id={} tags={}",
                id,
                format_tags(&parse_tags(&self.f_tags.text))
            );
            println!("REMINDERS_REPEAT id={} repeat={}", id, repeat_label(repeat));
        } else {
            let id = format!(
                "rem-{}",
                markhor_appkit::now_unix() * 1000 + self.items.len() as i64
            );
            self.items.push(Reminder {
                id: id.clone(),
                title: natural_title.clone().unwrap_or_else(|| self.f_title.text.trim().to_string()),
                due,
                done: false,
                notified: false,
                list: self.f_list.clone(),
                priority: self.f_priority,
                flagged: self.f_flagged,
                notes: self.f_notes.text.trim().to_string(),
                subtasks: Vec::new(),
                tags,
                repeat,
                expanded: true,
            });
            self.selected = Some(id.clone());
            self.status = "Reminder added".into();
            println!("REMINDERS_NEW title={}", self.f_title.text.trim());
            println!(
                "REMINDERS_TAGS id={} tags={}",
                id,
                format_tags(&parse_tags(&self.f_tags.text))
            );
            println!("REMINDERS_REPEAT id={} repeat={}", id, repeat_label(repeat));
        }
        self.save();
        // Modal editor: a successful commit closes it
        // (validation failures above return early and keep
        // it open with the status visible).
        self.editor_open = false;
        self.focus = 0;
    }

    fn toggle_done(&mut self, id: &str) {
        let mut rescheduled = None;
        if let Some(r) = self.items.iter_mut().find(|r| r.id == id) {
            rescheduled = toggle_reminder(r, markhor_appkit::now_local());
            println!("REMINDERS_TOGGLE id={} done={}", id, r.done);
            if let Some(next) = rescheduled {
                println!(
                    "REMINDERS_RESCHEDULE id={} due={} {} repeat={}",
                    id,
                    fmt_date(&next.date),
                    fmt_time(next.h, next.mi),
                    repeat_label(r.repeat)
                );
            }
        }
        if let Some(next) = rescheduled {
            self.status = format!(
                "Completed — next occurrence {} {}",
                fmt_date(&next.date),
                fmt_time(next.h, next.mi)
            );
            // Keep the editor in step with the rescheduled item.
            if self.selected.as_deref() == Some(id) {
                if let Some(r) = self.items.iter().find(|r| r.id == id).cloned() {
                    self.load_form(&r);
                }
            }
        }
        self.save();
    }

    /// Add the editor's subtask field to the selected reminder.
    /// With nothing selected, the form is committed first so a
    /// brand-new reminder can gain subtasks in one flow.
    fn add_subtask(&mut self) {
        let title = self.f_subtask.text.trim().to_string();
        if title.is_empty() {
            self.status = "Type a subtask first".into();
            return;
        }
        if self.selected.is_none() {
            self.commit();
        }
        let Some(pid) = self.selected.clone() else {
            return;
        };
        if let Some(r) = self.items.iter_mut().find(|r| r.id == pid) {
            let sid = format!("sub-{}-{}", markhor_appkit::now_unix() * 1000, r.subtasks.len());
            r.subtasks.push(Subtask {
                id: sid.clone(),
                title: title.clone(),
                done: false,
            });
            r.expanded = true;
            println!(
                "REMINDERS_SUBTASK_ADD parent={} id={} title={}",
                pid, sid, title
            );
        }
        self.f_subtask.set("");
        self.focus = 7;
        self.status = "Subtask added".into();
        self.save();
    }

    fn toggle_subtask(&mut self, pid: &str, sid: &str) {
        if let Some(r) = self.items.iter_mut().find(|r| r.id == pid) {
            if let Some(s) = r.subtasks.iter_mut().find(|s| s.id == sid) {
                s.done = !s.done;
                println!(
                    "REMINDERS_SUBTASK_TOGGLE parent={} id={} done={}",
                    pid, sid, s.done
                );
            }
        }
        self.save();
    }

    fn delete_subtask(&mut self, pid: &str, sid: &str) {
        if let Some(r) = self.items.iter_mut().find(|r| r.id == pid) {
            r.subtasks.retain(|s| s.id != sid);
            println!("REMINDERS_SUBTASK_DELETE parent={} id={}", pid, sid);
        }
        self.save();
    }
}

impl Rem {
    /// v0.0.44: retained-scene draw. Nodes: backdrop /
    /// sidebar / list content / editor form (incl. status) /
    /// dialog overlay. Typing in the form repaints the form
    /// node only; selecting a reminder repaints content +
    /// form; an unchanged frame paints/presents 0. Due
    /// reminders still fire through markhor-notify from the
    /// 20-second check in the event loop, untouched.
    fn draw(&mut self) {
        // R273: undo/redo affordance (see Calendar).
        {
            let field = self.focused_field_ref();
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
        // v0.0.165: measured layout (sidebar/form sized
        // to their labels, rows stack when narrow).
        let lay = self.layout(&m);
        let sw = lay.sw.min(w);
        // v0.0.72: clamp the list offset so deletions,
        // filtering or resizing cannot strand it past the
        // end (the wheel used to run it unbounded).
        let list_form_h = if self.editor_open { 0 } else { 64 };
        let editor_open = self.editor_open;
        let max_off = (self.visible().len() as i32
            - list_visible_rows(h, &m, list_form_h)).max(0);
        self.scroll = self.scroll.clamp(0, max_off);
        // v0.0.166: clamp the sidebar offset the same way
        // (list/tag deletion or a resize cannot strand
        // it) and log its geometry for the proof.
        {
            let n_tags = self.all_tags().len();
            let g = sidebar_geom(lay.sw, h, self.lists.len(), n_tags, self.side_scroll, &m);
            self.side_scroll = self.side_scroll.clamp(0, g.max_off);
            let g = sidebar_geom(lay.sw, h, self.lists.len(), n_tags, self.side_scroll, &m);
            let log = format!(
                "side lists={} tags={} top={} view_h={} content_h={} max_off={} offset={} \
                 track_x={} thumb_y={} thumb_h={} pitch={}",
                self.lists.len(), n_tags, g.top, g.view_h, g.content_h, g.max_off,
                self.side_scroll, g.track_x, g.thumb_y, g.thumb_h, sidebar_pitch(&m));
            if self.lines_log.last() != Some(&log) {
                println!("REMINDERS_SIDEBAR {}", log);
                self.lines_log.push(log);
            }
        }
        // v0.0.166: dialog geometry log (the modal is
        // sized to its measured message now).
        if let Some(dlg) = &self.dialog {
            let surf = cairo::ImageSurface::create(cairo::Format::ARgb32, 1, 1).unwrap();
            let ctx = cairo::Context::new(&surf).unwrap();
            let g = dialog_geometry(&ctx, w, h, dlg, &m);
            let log = format!(
                "dlg kind={} dw={} dh={} dx={} dy={} inner={} msg_w={} msg_h={} \
                 msg_lines={} msg_max_lines={} cancel_x={} cancel_w={} ok_x={} ok_w={} \
                 buttons_y={} field_y={}",
                dlg.kind, g.dw, g.dh, g.dx, g.dy, g.inner_w, g.msg_w, g.msg_h,
                g.msg_lines, g.msg_max_lines, g.cancel_x, g.cancel_w, g.ok_x, g.ok_w,
                g.buttons_y, g.field_y);
            if self.lines_log.last() != Some(&log) {
                println!("REMINDERS_DIALOG {}", log);
                self.lines_log.push(log);
            }
        }
        // v0.0.164/165: painted Add-button geometry plus
        // the measured label-fit slacks, logged so the
        // proof can assert Add clears the Dock band and
        // no fixed label ellipsises (min_slack >= 0).
        {
            let fy = h - lay.form_h;
            let add_y = fy + lay.add_y;
            // Bottom-most form row (Delete/New stack below
            // Update in a narrow pane).
            let bottom_y = fy
                + if self.selected.is_some() {
                    lay.add_y.max(lay.delnew_y)
                } else {
                    lay.add_y
                };
            let log = format!(
                "w={} h={} font_size_x10={} form_h={} add_y={} add_h={} add_bottom={} bottom_gap={} \
                 sw={} tile_w={} tile_inset={} tile_slack={} add_list_x={} add_list_w={} \
                 px={} pw={} tags_w={} repeat_x={} repeat_y={} repeat_w={} every_x={} every_w={} \
                 date_x={} date_w={} time_x={} time_y={} time_w={} list_x={} list_y={} list_w={} \
                 prio_y={} prio_w={} flag_x={} flag_y={} flag_w={} subtask_field_w={} \
                 subtask_btn_x={} subtask_btn_y={} subtask_btn_w={} status_row={} status_x={} \
                 status_y={} status_w={} add_x={} add_w={} delete_x={} new_x={} delnew_y={} \
                 min_slack={}",
                w, h, (m.font_size * 10.0).round() as i32, lay.form_h,
                add_y, m.button_height, add_y + m.button_height,
                h - (bottom_y + m.button_height),
                lay.sw, lay.tile_w, lay.tile_inset, lay.tile_slack,
                lay.add_list_x, lay.add_list_w,
                lay.px, lay.pw, lay.tags_w,
                lay.px + lay.repeat_x, fy + lay.repeat_y, lay.repeat_w,
                lay.px + lay.every_x, lay.every_w,
                lay.px + lay.date_x, lay.date_w,
                lay.px + lay.time_x, fy + lay.time_y, lay.time_w,
                lay.px + lay.list_x, fy + lay.list_y, lay.list_w,
                fy + lay.prio_y, lay.prio_w,
                lay.px + lay.flag_x, fy + lay.flag_y, lay.flag_w,
                lay.subtask_field_w,
                lay.px + lay.subtask_btn_x, fy + lay.subtask_btn_y, lay.subtask_btn_w,
                lay.status_row as i32, lay.px + lay.status_x,
                fy + lay.status_y, lay.status_w,
                lay.px, lay.add_w,
                lay.px + lay.delete_x, lay.px + lay.new_x, fy + lay.delnew_y,
                lay.min_slack);
            if !self.lines_log.contains(&log) {
                println!("REMINDERS_LINES {}", log);
                self.lines_log.push(log);
            }
        }
        let field_fp = |f: &Field| format!("{}|{}|{:?}", f.text, f.cursor, f.sel());
        let caret = markhor_appkit::caret_visible(&m, markhor_appkit::monotonic_ms());
        let today = markhor_appkit::now_local().date;
        let now_min = markhor_appkit::to_epoch_min(&markhor_appkit::now_local());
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
            let side = (field_fp(&self.query), self.focus == 5, self.filter.id(),
                format!("{:?}", self.lists), format!("{:?}", self.items), fmt_date(&today),
                self.side_scroll, self.scrollbar_shown(&m));
            specs.push(base(2, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&side.0).bool(side.1).bool(caret && side.1)
                    .str(&side.2).str(&side.3).str(&side.4).str(&side.5).i32(lay.sw)
                    .i32(side.6).bool(side.7).bool(editor_open);
            }));
        }
        {
            // Modal open: content node shrinks away; the
            // sheet node (full window) paints scrim+form
            // over the retained list, no double-paint bleed.
            let b = Bounds::new(sw, 0, (w - sw).max(0),
                if editor_open { 1 } else { (h - list_form_h - 8).max(0) });
            let ctl = self.ctl_fp(b);
            let content = (self.filter.id(), self.query.text.clone(),
                format!("{:?}", self.items), format!("{:?}", self.lists),
                self.selected.clone().unwrap_or_default(), self.scroll, fmt_date(&today),
                self.scrollbar_shown(&m));
            specs.push(base(3, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&content.0).str(&content.1).str(&content.2)
                    .str(&content.3).str(&content.4).i32(content.5).str(&content.6)
                    .bool(content.7).i64(now_min).i32(lay.sw).i32(list_form_h).bool(editor_open);
            }));
        }
        {
            let b = if self.editor_open {
                Bounds::new(0, 0, w, h)
            } else {
                Bounds::new(sw, (h - 64).max(0), (w - sw).max(0), 64.min(h))
            };
            let ctl = self.ctl_fp(b);
            // Modal open: fingerprint the capped form
            // geometry, not the pane's — a resize that
            // only changes the capped reflow (stacking)
            // must still repaint the sheet.
            let (form_pw_fp, form_h_fp) = if editor_open {
                let fl = self.layout_capped(&m);
                (fl.pw, fl.form_h)
            } else {
                (lay.pw, lay.form_h)
            };
            let form = (field_fp(&self.f_title), field_fp(&self.f_notes),
                field_fp(&self.f_tags), field_fp(&self.f_date), field_fp(&self.f_time),
                field_fp(&self.f_subtask), self.focus,
                self.selected.clone().unwrap_or_default(), self.f_list.clone(),
                self.f_priority, self.f_flagged, self.f_repeat_unit, self.f_repeat_every,
                self.status.clone(), format!("{:?}", self.lists));
            specs.push(base(4, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&form.0).str(&form.1).str(&form.2).str(&form.3)
                    .str(&form.4).str(&form.5).u64(form.6 as u64)
                    .bool(caret && form.6 != 0 && form.6 != 5)
                    .str(&form.7).str(&form.8).i64(form.9).bool(form.10)
                    .u64(form.11 as u64).u64(form.12 as u64).str(&form.13).str(&form.14).i32(lay.sw).i32(form_h_fp).i32(form_pw_fp).bool(editor_open);
            }));
        }
        if let Some(dlg) = &self.dialog {
            let b = Bounds::new(0, 0, w, h);
            let ctl = self.ctl_fp(b);
            let d = (dlg.title.clone(), dlg.message.clone(), dlg.kind.clone(),
                dlg.ok_label.clone(), dlg.field.as_ref().map(&field_fp).unwrap_or_default());
            specs.push(base(5, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&d.0).str(&d.1).str(&d.2).str(&d.3).str(&d.4).bool(caret);
            }));
        }
        if let Some((picker, target)) = &self.picker {
            let b = Bounds::new(0, 0, w, h);
            let fp = picker.fingerprint();
            let target = target.to_string();
            specs.push(base(6, b, &move |v: &mut VersionBuilder| {
                v.u64(fp).str(&target);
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
            // Sidebar (v0.0.165 measured layout).
            let lay = self.layout_with(&ctx, &m);
            let sw = lay.sw;
            markhor_render::set(&ctx, t.colors.c(&t.colors.surface).with_alpha(0.65));
            ctx.rectangle(0.0, 0.0, sw as f64, h as f64);
            let _ = ctx.fill();
            markhor_appkit::search_field(
                &ctx,
                &mut self.hits,
                14,
                14,
                sw - 28,
                &self.query.text.clone(),
                self.query.cursor,
                self.focus == 5,
                "Search",
                "field:search",
                Some("search:clear"),
                &m,
                &t,
            );
            let today = markhor_appkit::now_local().date;
            let smart: Vec<(Filter, &str, usize)> = vec![
                (
                    Filter::Today,
                    "Today",
                    self.items
                        .iter()
                        .filter(|r| !r.done && r.due.map(|d| d.date <= today).unwrap_or(false))
                        .count(),
                ),
                (
                    Filter::Scheduled,
                    "Scheduled",
                    self.items
                        .iter()
                        .filter(|r| !r.done && r.due.is_some())
                        .count(),
                ),
                (
                    Filter::Flagged,
                    "Flagged",
                    self.items.iter().filter(|r| !r.done && r.flagged).count(),
                ),
                (
                    Filter::Completed,
                    "Completed",
                    self.items.iter().filter(|r| r.done).count(),
                ),
                (
                    Filter::All,
                    "All",
                    self.items.iter().filter(|r| !r.done).count(),
                ),
            ];
            let mut y = 56;
            // Smart-view tiles, two per row (macOS Reminders).
            // v0.0.31 T9: 64px cards, 14px internal padding.
            // v0.0.165: at large text the inset yields to
            // selection_padding_x and the sidebar widens so
            // Scheduled/Completed fit whole (layout above).
            let tile_w = lay.tile_w;
            for (i, (filter, label, count)) in smart.iter().enumerate() {
                let tx = 14 + (i % 2) as i32 * (tile_w + 10);
                let ty = y + (i / 2) as i32 * 74;
                let active = &self.filter == filter;
                let bg = if active {
                    t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA)
                } else {
                    t.colors.c(&t.colors.surface)
                };
                markhor_render::fill_rounded(
                    &ctx,
                    tx as f64,
                    ty as f64,
                    tile_w as f64,
                    64.0,
                    m.card_radius,
                    bg,
                );
                markhor_render::stroke_rounded(
                    &ctx,
                    tx as f64,
                    ty as f64,
                    tile_w as f64,
                    64.0,
                    m.card_radius,
                    t.colors.c(&t.colors.border).with_alpha(0.8),
                    1.0,
                );
                // Number and label inset from both card
                // edges, vertically centred in their bands.
                markhor_render::draw_text_box_vcenter(
                    &ctx,
                    (tx + lay.tile_inset) as f64,
                    (ty + 8) as f64,
                    (tile_w - 2 * lay.tile_inset) as f64,
                    28.0,
                    &m.font_family,
                    m.font_size + 5.0,
                    markhor_render::Weight::Bold,
                    t.colors.c(&t.colors.text),
                    &count.to_string(),
                    false,
                );
                markhor_render::draw_text_box_vcenter(
                    &ctx,
                    (tx + lay.tile_inset) as f64,
                    (ty + 40) as f64,
                    (tile_w - 2 * lay.tile_inset) as f64,
                    18.0,
                    &m.font_family,
                    m.small_font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary),
                    label,
                    false,
                );
                self.hits
                    .push(tx, ty, tile_w, 64, &format!("filter:{}", filter.id()));
            }
            y += 74 * 3 + 10;
            markhor_render::draw_text_box(
                &ctx,
                16.0,
                y as f64,
                (lay.add_list_x - 16 - m.spacing_sm).max(0) as f64,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Semibold,
                t.colors.c(&t.colors.text_secondary),
                "My Lists",
                false,
            );
            markhor_appkit::button(
                &ctx,
                &mut self.hits,
                lay.add_list_x,
                y - 6,
                lay.add_list_w,
                "Add List",
                false,
                "list:new",
                &m,
                &t,
            );
            // v0.0.166: list rows + Tags section scroll
            // in px, clipped to the viewport below the
            // fixed header (sidebar_geom). Rows outside
            // the viewport are skipped, partial rows at
            // the edges clip, and hits register only the
            // visible part so Tab/clicks never land on a
            // row that is not painted.
            let all_tags = self.all_tags();
            let sg = sidebar_geom(sw, h, self.lists.len(), all_tags.len(), self.side_scroll, &m);
            let pitch = sidebar_pitch(&m);
            let row_h = m.sidebar_row_height;
            let side_off = self.side_scroll.clamp(0, sg.max_off);
            ctx.save().unwrap();
            ctx.rectangle(0.0, sg.top as f64, sw as f64, sg.view_h as f64);
            ctx.clip();
            let mut y = sg.top - side_off;
            for list in self.lists.clone() {
                if y + pitch <= sg.top {
                    y += pitch;
                    continue;
                }
                if y >= sg.top + sg.view_h {
                    break;
                }
                let active = self.filter == Filter::List(list.name.clone());
                if active {
                    markhor_render::fill_rounded(
                        &ctx,
                        8.0,
                        y as f64,
                        (sw - 16) as f64,
                        row_h as f64,
                        m.selection_radius,
                        t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA),
                    );
                }
                // List disc carries the ≡ glyph: the
                // filled pair, not raw swatch + white
                // (1.4:1 yellow, ~2:1 orange/green).
                let (disc_fill, disc_ink) =
                    markhor_theme::filled_pair(swatch_hex(&list.colour));
                ctx.new_path();
                ctx.arc(26.0, (y + row_h / 2) as f64, 8.0, 0.0, std::f64::consts::TAU);
                markhor_render::set(&ctx, disc_fill);
                let _ = ctx.fill();
                markhor_render::draw_text_box_vcenter(
                    &ctx,
                    18.0,
                    y as f64,
                    16.0,
                    row_h as f64,
                    &m.font_family,
                    10.0,
                    markhor_render::Weight::Bold,
                    disc_ink,
                    "≡",
                    true,
                );
                let count = self
                    .items
                    .iter()
                    .filter(|r| r.list == list.name && !r.done)
                    .count();
                // v0.0.165: count box sized to its digits;
                // the (user-data) name ellipsises into what
                // remains instead of the count truncating.
                let count_w = 34.max(
                    markhor_render::text_size(
                        &ctx,
                        &m.font_family,
                        m.small_font_size,
                        markhor_render::Weight::Normal,
                        &count.to_string(),
                    )
                    .0
                    .ceil() as i32
                        + m.spacing_xs,
                );
                let count_x = sw - 14 - count_w;
                markhor_render::draw_text_box_vcenter(
                    &ctx,
                    44.0,
                    y as f64,
                    (count_x - m.spacing_xs - 44).max(0) as f64,
                    row_h as f64,
                    &m.font_family,
                    m.font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text),
                    &list.name,
                    false,
                );
                markhor_render::draw_text_box_vcenter(
                    &ctx,
                    count_x as f64,
                    y as f64,
                    count_w as f64,
                    row_h as f64,
                    &m.font_family,
                    m.small_font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary),
                    &count.to_string(),
                    true,
                );
                let hy = y.max(sg.top);
                let hh = (y + row_h).min(sg.top + sg.view_h) - hy;
                if hh >= m.spacing_sm {
                    self.hits
                        .push(8, hy, sw - 16, hh, &format!("filter:list:{}", list.name));
                }
                y += pitch;
            }
            // Tags section (only tags actually in use),
            // inside the same scroll viewport.
            if !all_tags.is_empty() {
                y += 10;
                markhor_render::draw_text_box(
                    &ctx,
                    16.0,
                    y as f64,
                    (sw - 32).max(0) as f64,
                    &m.font_family,
                    m.small_font_size,
                    markhor_render::Weight::Semibold,
                    t.colors.c(&t.colors.text_secondary),
                    "Tags",
                    false,
                );
                y += 26;
                for (tag, count) in &all_tags {
                    if y + pitch <= sg.top {
                        y += pitch;
                        continue;
                    }
                    if y >= sg.top + sg.view_h {
                        break;
                    }
                    if self.filter == Filter::Tag(tag.clone()) {
                        markhor_render::fill_rounded(
                            &ctx,
                            8.0,
                            y as f64,
                            (sw - 16) as f64,
                            row_h as f64,
                            m.selection_radius,
                            t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA),
                        );
                    }
                    let count_w = 34.max(
                        markhor_render::text_size(
                            &ctx,
                            &m.font_family,
                            m.small_font_size,
                            markhor_render::Weight::Normal,
                            &count.to_string(),
                        )
                        .0
                        .ceil() as i32
                            + m.spacing_xs,
                    );
                    let count_x = sw - 14 - count_w;
                    markhor_render::draw_text_box_vcenter(
                        &ctx,
                        20.0,
                        y as f64,
                        (count_x - m.spacing_xs - 20).max(0) as f64,
                        row_h as f64,
                        &m.font_family,
                        m.font_size,
                        markhor_render::Weight::Normal,
                        t.colors.c(&t.colors.accent),
                        &format!("#{}", tag),
                        false,
                    );
                    markhor_render::draw_text_box_vcenter(
                        &ctx,
                        count_x as f64,
                        y as f64,
                        count_w as f64,
                        row_h as f64,
                        &m.font_family,
                        m.small_font_size,
                        markhor_render::Weight::Normal,
                        t.colors.c(&t.colors.text_secondary),
                        &count.to_string(),
                        true,
                    );
                    let hy = y.max(sg.top);
                    let hh = (y + row_h).min(sg.top + sg.view_h) - hy;
                    if hh >= m.spacing_sm {
                        self.hits
                            .push(8, hy, sw - 16, hh, &format!("filter:tag:{}", tag));
                    }
                    y += pitch;
                }
            }
            ctx.restore().unwrap();
            // v0.0.166 sidebar scrollbar thumb (shared
            // geometry with the press hit-test).
            if sg.max_off > 0 && self.scrollbar_shown(&m) {
                markhor_render::fill_rounded(
                    &ctx,
                    sg.track_x as f64,
                    sg.thumb_y as f64,
                    6.0,
                    sg.thumb_h as f64,
                    m.radius_xs,
                    t.colors.c(&t.colors.text_secondary).with_alpha(0.7),
                );
            }
            // Main pane.
            let px = lay.px;
            let pw = lay.pw;
            let head_col = match &self.filter {
                Filter::List(n) => self.list_colour(n),
                Filter::Today => swatch_rgba("blue"),
                Filter::Scheduled => swatch_rgba("red"),
                Filter::Flagged => swatch_rgba("orange"),
                Filter::Completed => t.colors.c(&t.colors.text_secondary),
                Filter::All => t.colors.c(&t.colors.text),
                Filter::Tag(_) => t.colors.c(&t.colors.accent),
            };
            // v0.0.165: header bounded to the pane (a long
            // list name ellipsises instead of painting
            // past the window edge).
            markhor_render::draw_text_box(
                &ctx,
                px as f64,
                14.0,
                pw as f64,
                &m.font_family,
                m.font_size + 9.0,
                markhor_render::Weight::Bold,
                head_col,
                &if self.query.text.is_empty() {
                    self.filter.title()
                } else {
                    "Search Results".into()
                },
                false,
            );
            let items = self.visible();
            // r300fix batch3: editor is modal; the list
            // reserves only the New Reminder bar when
            // closed, full height behind the scrim when open.
            let form_h = if self.editor_open { 0 } else { 64 };
            let mut iy = list_top(&m);
            if items.is_empty() {
                let (title, hint) = match &self.filter {
                    Filter::Completed => (
                        "No Completed Reminders",
                        "Completed reminders will appear here.",
                    ),
                    Filter::Flagged => ("No Flagged Reminders", "Flag a reminder to see it here."),
                    Filter::Tag(_) => (
                        "No Tagged Reminders",
                        "Add this tag to a reminder to see it here.",
                    ),
                    Filter::Today => (
                        "Nothing Due Today",
                        "Reminders due today or overdue appear here.",
                    ),
                    _ => ("No Reminders", "Add one with New Reminder below."),
                };
                // v0.0.165: empty state bounded to the pane
                // (the shared 600 px box clipped its hint
                // in a narrow window); when stacked form
                // rows leave a short list area the icon and
                // then the hint yield rather than painting
                // under the form.
                let area_h = h - form_h;
                if area_h >= 220 {
                    markhor_appkit::empty_state_w(
                        &ctx,
                        &mut self.icons,
                        "gnome-todo",
                        title,
                        hint,
                        (px + w) as f64 / 2.0,
                        (area_h / 2) as f64,
                        pw as f64,
                        &m,
                        &t,
                    );
                } else {
                    markhor_render::draw_text_box(
                        &ctx,
                        px as f64,
                        (LIST_TOP + m.spacing_sm) as f64,
                        pw as f64,
                        &m.font_family,
                        m.heading_font_size,
                        markhor_render::Weight::Semibold,
                        t.colors.c(&t.colors.text_secondary),
                        title,
                        true,
                    );
                    if area_h >= 150 {
                        markhor_render::draw_text_multiline(
                            &ctx,
                            px as f64,
                            (LIST_TOP + m.spacing_sm) as f64
                                + markhor_render::line_height(&m, m.heading_font_size)
                                + m.spacing_xs as f64,
                            pw as f64,
                            &m.font_family,
                            m.font_size,
                            markhor_render::Weight::Normal,
                            t.colors.c(&t.colors.text_secondary),
                            hint,
                            2,
                            true,
                        );
                    }
                }
            }
            let now_min = markhor_appkit::to_epoch_min(&markhor_appkit::now_local());
            for r in items.iter().skip(self.scroll.max(0) as usize) {
                // Whole rows only: never paint a row card
                // half under the editor form (v0.0.165).
                if iy + 47 > h - form_h - 8 {
                    break;
                }
                let active = self.selected.as_deref() == Some(r.id.as_str());
                if active {
                    markhor_render::fill_rounded(
                        &ctx,
                        (px - 8) as f64,
                        (iy - 5) as f64,
                        (pw + 16) as f64,
                        52.0,
                        m.selection_radius,
                        t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA),
                    );
                }
                // Checkbox circle in the list colour. Done
                // (and done subtasks below) carry a
                // checkmark, so the filled state takes the
                // filled pair; the empty ring keeps the
                // true colour as a stroke.
                let col = self.list_colour(&r.list);
                let (box_fill, box_ink) =
                    markhor_theme::filled_pair(self.list_colour_hex(&r.list));
                if r.done {
                    markhor_appkit::draw_check_disc(&ctx, (px + 12) as f64,
                        (iy + 10) as f64, 20.0, box_fill, box_ink, &m);
                } else {
                    ctx.new_path();
                    ctx.arc(
                        (px + 12) as f64,
                        (iy + 10) as f64,
                        10.0,
                        0.0,
                        std::f64::consts::TAU,
                    );
                    markhor_render::set(&ctx, col);
                    ctx.set_line_width(1.6);
                    let _ = ctx.stroke();
                }
                self.hits
                    .push(px, iy - 2, 26, 26, &format!("toggle:{}", r.id));
                let prio = markhor_appkit::priority_marks(r.priority); // R287
                let title_col = if r.done {
                    t.colors.c(&t.colors.text_secondary)
                } else {
                    t.colors.c(&t.colors.text)
                };
                markhor_render::draw_text_box_vcenter(
                    &ctx,
                    (px + 36) as f64,
                    (iy - 3) as f64,
                    // Ends before the +/flag cluster at
                    // px+pw-66 (v0.0.165: the old pw-72 box
                    // ran under it in a narrow pane).
                    (pw - 108).max(0) as f64,
                    24.0,
                    &m.font_family,
                    m.font_size,
                    markhor_render::Weight::Normal,
                    title_col,
                    &format!("{}{}", prio, r.title),
                    false,
                );
                if r.flagged {
                    // Flag glyph: pole + pennant, drawn.
                    let fx = (px + pw - 18) as f64;
                    let fy = (iy + 1) as f64;
                    markhor_render::set(&ctx, swatch_rgba("orange"));
                    ctx.rectangle(fx, fy, 1.8, 16.0);
                    let _ = ctx.fill();
                    ctx.move_to(fx + 1.8, fy);
                    ctx.line_to(fx + 13.0, fy + 4.5);
                    ctx.line_to(fx + 1.8, fy + 9.0);
                    ctx.close_path();
                    let _ = ctx.fill();
                }
                // Sub-line: [list ·] notes · repeat · #tags · subtask progress.
                let mut parts: Vec<String> = Vec::new();
                if !matches!(self.filter, Filter::List(_)) {
                    parts.push(r.list.clone());
                }
                if !r.notes.is_empty() {
                    parts.push(r.notes.clone());
                }
                if r.repeat.is_some() {
                    parts.push(format!("\u{21bb} {}", r.repeat.map(|rp| markhor_appkit::fmt_repeat(rp.unit.as_str(), rp.every as i64)).unwrap_or_default())); // R286
                }
                if !r.tags.is_empty() {
                    parts.push(format_tags(&r.tags));
                }
                if !r.subtasks.is_empty() {
                    let done_n = r.subtasks.iter().filter(|s| s.done).count();
                    parts.push(markhor_appkit::fmt_done_of(done_n, r.subtasks.len(), "subtasks")); // R298
                }
                let sub = parts.join(" \u{b7} ");
                if let Some(due) = r.due {
                    let overdue = !r.done && markhor_appkit::to_epoch_min(&due) < now_min;
                    let label = format!("{} {}",
                        markhor_appkit::relative_day_label(&due.date, &today),
                        fmt_time(due.h, due.mi));
                    let col2 = if overdue {
                        swatch_rgba("red")
                    } else {
                        t.colors.c(&t.colors.text_secondary)
                    };
                    let prefix = if overdue { "Overdue \u{b7} " } else { "" };
                    // v0.0.165: due label bounded to the row
                    // (was unbounded draw_text_vcenter; at
                    // font_size 17 in a narrow pane it
                    // painted past the row and the sub-line
                    // box went negative).
                    let mut due_text = format!("{}{}", prefix, label);
                    let (mut due_w, _) = markhor_render::text_size(
                        &ctx,
                        &m.font_family,
                        m.small_font_size,
                        markhor_render::Weight::Normal,
                        &due_text,
                    );
                    // Narrow pane: the red date alone fits
                    // whole where "Overdue · <date>" would
                    // ellipsise — drop the prefix (colour
                    // already signals overdue).
                    if due_w > (pw - 68) as f64 && !prefix.is_empty() {
                        let (label_w, _) = markhor_render::text_size(
                            &ctx,
                            &m.font_family,
                            m.small_font_size,
                            markhor_render::Weight::Normal,
                            &label,
                        );
                        if label_w <= (pw - 68) as f64 {
                            due_text = label.clone();
                            due_w = label_w;
                        }
                    }
                    markhor_render::draw_text_box_vcenter(
                        &ctx,
                        (px + 36) as f64,
                        (iy + 23 + (m.font_size-11.0).max(0.0) as i32) as f64,
                        (pw - 68).max(0) as f64,
                        20.0,
                        &m.font_family,
                        m.small_font_size,
                        markhor_render::Weight::Normal,
                        col2,
                        &due_text,
                        false,
                    );
                    // Omit the sub-line rather than showing
                    // a lone ellipsis in a tiny remainder box.
                    if !sub.is_empty() && (pw - 80) as f64 - due_w >= 40.0 {
                        markhor_render::draw_text_box_vcenter(
                            &ctx,
                            (px + 48) as f64 + due_w,
                            (iy + 23 + (m.font_size-11.0).max(0.0) as i32) as f64,
                            (pw - 80) as f64 - due_w,
                            20.0,
                            &m.font_family,
                            m.small_font_size,
                            markhor_render::Weight::Normal,
                            t.colors.c(&t.colors.text_secondary),
                            &sub,
                            false,
                        );
                    }
                } else {
                    markhor_render::draw_text_box_vcenter(
                        &ctx,
                        (px + 36) as f64,
                        (iy + 23 + (m.font_size-11.0).max(0.0) as i32) as f64,
                        (pw - 68) as f64,
                        20.0,
                        &m.font_family,
                        m.small_font_size,
                        markhor_render::Weight::Normal,
                        t.colors.c(&t.colors.text_secondary),
                        &sub,
                        false,
                    );
                }
                self.hits
                    .push(px + 30, iy - 5, pw - 30, 52, &format!("item:{}", r.id));
                // Right cluster (pushed after the row hit so they win):
                // "+" adds a subtask, chevron expands/collapses them.
                markhor_render::draw_text_box_vcenter(
                    &ctx,
                    (px + pw - 66) as f64,
                    (iy - 3) as f64,
                    20.0,
                    24.0,
                    &m.font_family,
                    m.font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary),
                    "+",
                    true,
                );
                self.hits.push(
                    px + pw - 66,
                    iy - 5,
                    20,
                    24,
                    &format!("subtask:new:{}", r.id),
                );
                if !r.subtasks.is_empty() {
                    markhor_render::draw_text_box_vcenter(
                        &ctx,
                        (px + pw - 44) as f64,
                        (iy - 5) as f64,
                        22.0,
                        24.0,
                        &m.font_family,
                        m.small_font_size,
                        markhor_render::Weight::Normal,
                        t.colors.c(&t.colors.text_secondary),
                        if r.expanded { "\u{25be}" } else { "\u{25b8}" },
                        true,
                    );
                    self.hits
                        .push(px + pw - 44, iy - 5, 22, 24, &format!("expand:{}", r.id));
                }
                iy += list_row_pitch(&m);
                // Indented subtask rows (one level, macOS style).
                if r.expanded {
                    for sub_task in &r.subtasks {
                        if iy + 20 > h - form_h - 8 {
                            break;
                        }
                        let sx = px + 34;
                        ctx.new_path();
                        ctx.arc(
                            (sx + 9) as f64,
                            (iy + 2) as f64,
                            8.0,
                            0.0,
                            std::f64::consts::TAU,
                        );
                        if sub_task.done {
                            markhor_render::set(&ctx, box_fill);
                            let _ = ctx.fill();
                            markhor_render::draw_text_box_vcenter(
                                &ctx,
                                sx as f64,
                                (iy - 7) as f64,
                                18.0,
                                18.0,
                                &m.font_family,
                                m.caption_font_size,
                                markhor_render::Weight::Bold,
                                box_ink,
                                "\u{2713}",
                                true,
                            );
                        } else {
                            markhor_render::set(&ctx, col);
                            ctx.set_line_width(1.4);
                            let _ = ctx.stroke();
                        }
                        markhor_render::draw_text_box_vcenter(
                            &ctx,
                            (sx + 26) as f64,
                            (iy - 12) as f64,
                            (pw - 110) as f64,
                            28.0,
                            &m.font_family,
                            m.font_size,
                            markhor_render::Weight::Normal,
                            if sub_task.done {
                                t.colors.c(&t.colors.text_secondary)
                            } else {
                                t.colors.c(&t.colors.text)
                            },
                            &sub_task.title,
                            false,
                        );
                        markhor_render::draw_text_box_vcenter(
                            &ctx,
                            (px + pw - 30) as f64,
                            (iy - 12) as f64,
                            22.0,
                            28.0,
                            &m.font_family,
                            m.font_size,
                            markhor_render::Weight::Normal,
                            t.colors.c(&t.colors.text_secondary),
                            "\u{d7}",
                            true,
                        );
                        self.hits
                            .push(sx + 22, iy - 12, pw - 80, 28, &format!("item:{}", r.id));
                        self.hits.push(
                            sx,
                            iy - 12,
                            22,
                            28,
                            &format!("subtask:toggle:{}:{}", r.id, sub_task.id),
                        );
                        self.hits.push(
                            px + pw - 30,
                            iy - 12,
                            22,
                            28,
                            &format!("subtask:delete:{}:{}", r.id, sub_task.id),
                        );
                        iy += 32;
                    }
                    if !r.subtasks.is_empty() {
                        iy += 6;
                    }
                }
            }
            // v0.0.72 reminders-list scrollbar thumb (shared
            // geometry with the press hit-test), painted
            // over the rows only while shown.
            if self.scrollbar_shown(&m) {
                if let Some(sb) = list_scrollbar(w, h, items.len(), self.scroll, &self.theme.metrics, form_h) {
                    markhor_render::fill_rounded(
                        &ctx,
                        sb.track_x as f64,
                        sb.thumb_y as f64,
                        6.0,
                        sb.thumb_h as f64,
                        m.radius_xs,
                        t.colors.c(&t.colors.text_secondary).with_alpha(0.7),
                    );
                }
            }
            // r300fix batch3: editor MODAL (owner: new
            // reminder opens in a modal/page, not inline).
            // Closed: a New Reminder bar under a full-height
            // list. Open: scrim + centred sheet reusing the
            // measured form layout (v0.0.165), translated;
            // hits added while translated are offset back.
            if !self.editor_open {
                let bar_y = h - 56;
                markhor_appkit::button(&ctx, &mut self.hits, px, bar_y, 168,
                    "+ New Reminder", false, "new", &m, &t);
                if !self.status.is_empty() {
                    markhor_render::draw_text_box_vcenter(&ctx, (px + 180) as f64,
                        bar_y as f64, (pw - 180).max(0) as f64, m.button_height as f64,
                        &m.font_family, m.small_font_size,
                        markhor_render::Weight::Normal,
                        t.colors.c(&t.colors.text_secondary), &self.status, false);
                }
            } else {
            markhor_render::paint_scrim(&ctx, 0.0, 0.0, w as f64, h as f64);
            self.hits.push(0, 0, w, h, "editor:cancel");
            // Batch C (owner: still inline): the sheet is
            // centred in the WHOLE window, not anchored to
            // the list pane where it read as an inline
            // card in the list. r300fix3 (owner: modal
            // too large/stretched): the sheet is capped
            // at MODAL_MAX_W and the form is measured at
            // that capped width (flay), so fields reflow
            // inside it instead of stretching with the
            // pane; paint and hits share flay + (dx, dy).
            // Header carries Cancel | title | Save.
            let flay = self.layout_capped_with(&ctx, &m);
            let pw = flay.pw;
            let (sheet_x, sheet_y, sheet_w, sheet_h, dx, dy) =
                modal_sheet_geom(w, h, px, pw, flay.form_h);
            let modal_log = format!("modal sheet={},{},{}x{} win={}x{} form_pw={}",
                sheet_x, sheet_y, sheet_w, sheet_h, w, h, pw);
            if !self.lines_log.contains(&modal_log) {
                println!("REMINDERS_MODAL {}", modal_log);
                self.lines_log.push(modal_log);
            }
            let hits_before = self.hits.list.len();
            ctx.save().unwrap();
            ctx.translate(dx as f64, dy as f64);
            let fy = h - flay.form_h;
            // Grouped form card (2026-12-30): the editor
            // reads as one surface, header inside it.
            // r300fix5: card top 28 above form origin so
            // header Cancel (fy-12) gets 16px above it,
            // matching the padding below the form.
            markhor_render::draw_shadow(&ctx, &m, (px - 12) as f64, (fy - 28) as f64, (pw + 24) as f64, (flay.form_h + 20) as f64, 16.0);
            markhor_render::fill_rounded(&ctx, (px - 12) as f64, (fy - 28) as f64, (pw + 24) as f64, (flay.form_h + 20) as f64, 16.0, t.colors.c(&t.colors.surface));
            markhor_render::stroke_rounded(&ctx, (px as f64 - 11.5), (fy as f64 - 27.5), (pw + 23) as f64, (flay.form_h + 19) as f64, 16.0, t.colors.c(&t.colors.border).with_alpha(0.6), 1.0);
            markhor_render::draw_text_box(
                &ctx,
                (px + 92) as f64,
                fy as f64,
                (pw - 184).max(0) as f64,
                &m.font_family,
                m.font_size,
                markhor_render::Weight::Semibold,
                t.colors.c(&t.colors.text),
                if self.selected.is_some() {
                    "Edit Reminder"
                } else {
                    "New Reminder"
                },
                true,
            );
            draw_field(
                &ctx,
                &mut self.hits,
                px,
                fy + 24 + (m.font_size-11.0).max(0.0) as i32,
                pw,
                &self.f_title,
                self.focus == 1,
                "Reminder title",
                "field:title",
                &m,
                &t,
            );
            draw_field(
                &ctx,
                &mut self.hits,
                px,
                fy + 24 + (m.font_size-11.0).max(0.0) as i32 + m.field_height + 6,
                pw,
                &self.f_notes,
                self.focus == 2,
                "Notes",
                "field:notes",
                &m,
                &t,
            );
            draw_field(
                &ctx,
                &mut self.hits,
                px,
                fy + flay.tags_y,
                flay.tags_w,
                &self.f_tags,
                self.focus == 6,
                "Tags: #work, #home",
                "field:tags",
                &m,
                &t,
            );
            let repeat_label_btn = match self.f_repeat_unit {
                1 => "Repeat: Daily",
                2 => "Repeat: Weekly",
                3 => "Repeat: Monthly",
                4 => "Repeat: Yearly",
                _ => "Repeat: None",
            };
            markhor_appkit::button(
                &ctx,
                &mut self.hits,
                px + flay.repeat_x,
                fy + flay.repeat_y,
                flay.repeat_w,
                repeat_label_btn,
                self.f_repeat_unit != 0,
                "cycle:repeat",
                &m,
                &t,
            );
            markhor_appkit::button(
                &ctx,
                &mut self.hits,
                px + flay.every_x,
                fy + flay.every_y,
                flay.every_w,
                &format!("Every: {}", self.f_repeat_every),
                false,
                "cycle:repeat-every",
                &m,
                &t,
            );
            markhor_render::draw_text_box_vcenter(
                &ctx,
                px as f64,
                (fy + flay.due_y) as f64,
                (flay.date_x - m.spacing_sm).max(0) as f64,
                28.0,
                &m.font_family,
                m.font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                "Due",
                false,
            );
            draw_field(
                &ctx,
                &mut self.hits,
                px + flay.date_x,
                fy + flay.due_y,
                flay.date_w,
                &self.f_date,
                self.focus == 3,
                "YYYY-MM-DD",
                "field:date",
                &m,
                &t,
            );
            draw_field(
                &ctx,
                &mut self.hits,
                px + flay.time_x,
                fy + flay.time_y,
                flay.time_w,
                &self.f_time,
                self.focus == 4,
                "HH:MM",
                "field:time",
                &m,
                &t,
            );
            // r100fix1: picker buttons on the due
            // date/time fields (typed entry still works).
            markhor_appkit::button(
                &ctx, &mut self.hits,
                px + flay.date_x + flay.date_w - 26,
                fy + flay.due_y + 2, 24, "\u{25be}", false,
                "pick:date", &m, &t);
            markhor_appkit::button(
                &ctx, &mut self.hits,
                px + flay.time_x + flay.time_w - 26,
                fy + flay.time_y + 2, 24, "\u{25be}", false,
                "pick:time", &m, &t);
            ctx.new_path();
            ctx.arc(
                (px + flay.dot_cx) as f64,
                (fy + flay.list_y + 13) as f64,
                6.0,
                0.0,
                std::f64::consts::TAU,
            );
            markhor_render::set(&ctx, self.list_colour(&self.f_list));
            let _ = ctx.fill();
            markhor_appkit::button(
                &ctx,
                &mut self.hits,
                px + flay.list_x,
                fy + flay.list_y,
                flay.list_w,
                &self.f_list.clone(),
                false,
                "cycle:list",
                &m,
                &t,
            );
            let prio_label = markhor_appkit::priority_label(self.f_priority); // R287
            markhor_appkit::button(
                &ctx,
                &mut self.hits,
                px,
                fy + flay.prio_y,
                flay.prio_w,
                prio_label,
                false,
                "cycle:priority",
                &m,
                &t,
            );
            markhor_appkit::button(
                &ctx,
                &mut self.hits,
                px + flay.flag_x,
                fy + flay.flag_y,
                flay.flag_w,
                if self.f_flagged { "Flagged" } else { "Flag" },
                self.f_flagged,
                "toggle:flag",
                &m,
                &t,
            );
            draw_field(
                &ctx,
                &mut self.hits,
                px,
                fy + flay.subtask_y,
                flay.subtask_field_w,
                &self.f_subtask,
                self.focus == 7,
                "Add subtask",
                "field:subtask",
                &m,
                &t,
            );
            // R71: subtask needs a selected reminder;
            // disabled (not live-looking) until then.
            markhor_appkit::button_state(
                &ctx,
                &mut self.hits,
                px + flay.subtask_btn_x,
                fy + flay.subtask_btn_y,
                flay.subtask_btn_w,
                "Add Subtask",
                false,
                "subtask:add",
                markhor_appkit::ControlState {
                    disabled: self.selected.is_none(),
                    ..Default::default()
                },
                &m,
                &t,
            );
            // Save lives in the sheet header (below);
            // Delete is the only footer action, edit only.
            if self.selected.is_some() {
                markhor_appkit::button(
                    &ctx,
                    &mut self.hits,
                    px,
                    fy + flay.add_y,
                    flay.delete_w.max(96),
                    "Delete",
                    false,
                    "delete",
                    &m,
                    &t,
                );
            }
            if !self.status.is_empty() {
                if flay.status_row {
                    // Wrapped status row above Add, sized
                    // by measured line height in the layout.
                    markhor_render::draw_text_multiline(
                        &ctx,
                        px as f64,
                        (fy + flay.status_y) as f64,
                        pw as f64,
                        &m.font_family,
                        m.small_font_size,
                        markhor_render::Weight::Normal,
                        t.colors.c(&t.colors.text_secondary),
                        &self.status,
                        0,
                        false,
                    );
                } else {
                    markhor_render::draw_text_box_vcenter(
                        &ctx,
                        (px + if self.selected.is_some() { flay.delete_w.max(96) + 12 } else { 0 }) as f64,
                        (fy + flay.status_y) as f64,
                        (pw - if self.selected.is_some() { flay.delete_w.max(96) + 12 } else { 0 }).max(0) as f64,
                        m.button_height as f64,
                        &m.font_family,
                        m.small_font_size,
                        markhor_render::Weight::Normal,
                        t.colors.c(&t.colors.text_secondary),
                        &self.status,
                        false,
                    );
                }
            }
            // Modal header: Cancel left, Save right
            // (primary). Esc / scrim also cancel; Enter
            // also saves (commit closes on success).
            markhor_appkit::button(&ctx, &mut self.hits, px, fy - 12, 84,
                "Cancel", false, "editor:cancel", &m, &t);
            markhor_appkit::button(&ctx, &mut self.hits, px + pw - 84, fy - 12, 84,
                "Save", true, "commit", &m, &t);
            ctx.restore().unwrap();
            for hit in self.hits.list[hits_before..].iter_mut() {
                hit.0 += dx;
                hit.1 += dy;
            }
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
}

impl Rem {
    fn menubar(&self) -> markhor_appkit::appmenu::Menus {
        vec![
            (
                "File".into(),
                vec![
                    ("New Reminder".into(), "new".into()),
                    ("New List".into(), "list:new".into()),
                    ("Add Subtask".into(), "subtask:focus".into()),
                    ("-".into(), "".into()),
                    ("Delete Reminder".into(), "delete".into()),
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
                    ("Today".into(), "filter:today".into()),
                    ("Scheduled".into(), "filter:scheduled".into()),
                    ("Flagged".into(), "filter:flagged".into()),
                    ("Completed".into(), "filter:completed".into()),
                    ("All".into(), "filter:all".into()),
                ],
            ),
            (
                "Help".into(),
                vec![("About Reminders".into(), "about".into())],
            ),
        ]
    }

    fn focused_field_ref(&self) -> Option<&Field> {
        match self.focus {
            1 => Some(&self.f_title),
            2 => Some(&self.f_notes),
            3 => Some(&self.f_date),
            4 => Some(&self.f_time),
            5 => Some(&self.query),
            6 => Some(&self.f_tags),
            7 => Some(&self.f_subtask),
            _ => None,
        }
    }

    fn focused_field(&mut self) -> Option<&mut Field> {
        match self.focus {
            1 => Some(&mut self.f_title),
            2 => Some(&mut self.f_notes),
            3 => Some(&mut self.f_date),
            4 => Some(&mut self.f_time),
            5 => Some(&mut self.query),
            6 => Some(&mut self.f_tags),
            7 => Some(&mut self.f_subtask),
            _ => None,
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
            "list:new" => {
                if value.is_empty() {
                    self.status = "List needs a name".into();
                } else if self.lists.iter().any(|l| l.name == value) {
                    self.status = "A list with that name exists".into();
                } else {
                    let colour = SWATCHES[self.lists.len() % SWATCHES.len()].0.to_string();
                    self.lists.push(RemList {
                        name: value.clone(),
                        colour,
                    });
                    self.filter = Filter::List(value.clone());
                    self.f_list = value.clone();
                    // v0.0.166: the new list is appended
                    // past the fold when many lists exist;
                    // scroll it into view (selection stays
                    // visible).
                    {
                        let m = self.theme.metrics.clone();
                        self.side_scroll = sidebar_reveal_list(
                            self.lists.len() - 1, self.lists.len(),
                            self.all_tags().len(), self.h, self.side_scroll, &m);
                    }
                    self.save();
                    self.status = format!("List {} created", value);
                    println!("REMINDERS_LIST_NEW name={}", value);
                }
            }
            "list:rename" => {
                if let Some(old) = self.menu_list.clone() {
                    if !value.is_empty()
                        && !self.lists.iter().any(|l| l.name == value && l.name != old)
                    {
                        for l in self.lists.iter_mut() {
                            if l.name == old {
                                l.name = value.clone();
                            }
                        }
                        for r in self.items.iter_mut() {
                            if r.list == old {
                                r.list = value.clone();
                            }
                        }
                        if self.filter == Filter::List(old.clone()) {
                            self.filter = Filter::List(value.clone());
                        }
                        if self.f_list == old {
                            self.f_list = value.clone();
                        }
                        self.save();
                        self.status = "List renamed".into();
                        println!("REMINDERS_LIST_RENAME {} -> {}", old, value);
                    } else {
                        self.status = "Cannot rename to that name".into();
                    }
                }
            }
            "list:delete" => {
                if let Some(name) = self.menu_list.clone() {
                    if self.lists.len() <= 1 {
                        self.status = "Keep at least one list".into();
                    } else {
                        self.lists.retain(|l| l.name != name);
                        self.items.retain(|r| r.list != name);
                        if self.filter == Filter::List(name.clone()) {
                            self.filter = Filter::All;
                        }
                        self.clear_form();
                        self.save();
                        self.status = format!("List {} deleted", name);
                        println!("REMINDERS_LIST_DELETE name={}", name);
                    }
                }
            }
            _ => {}
        }
        self.draw();
    }

    fn act(&mut self, action: &str) {
        if action == "pick:date" || action == "pick:time" {
            let picker = if action == "pick:date" {
                markhor_appkit::Picker::date(
                    "Due date",
                    markhor_appkit::parse_iso_date(&self.f_date.text),
                    true)
            } else {
                let (hh, mi) = markhor_appkit::parse_hhmm(&self.f_time.text)
                    .unwrap_or((9, 0));
                markhor_appkit::Picker::time("Due time", hh, mi)
            };
            println!("REMINDERS_PICKER {} {}",
                action, picker.log_line(self.w, self.h,
                                        &self.theme.metrics));
            self.picker = Some((picker,
                if action == "pick:date" { "date" } else { "time" }));
            self.draw();
            return;
        }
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
        // Modal editor owns the window: list/sidebar/menu
        // actions cannot fire underneath it (scrim hit
        // already blocks pointer; this blocks menu/shortcut
        // routes too).
        if self.editor_open && !matches!(action,
            "commit" | "editor:cancel" | "delete" | "subtask:add"
            | "cycle:repeat" | "cycle:repeat-every" | "cycle:list"
            | "cycle:priority" | "toggle:flag"
            | "field:title" | "field:notes" | "field:date"
            | "field:time" | "field:tags" | "field:subtask")
            && !action.starts_with("edit:") {
            println!("REMINDERS_MODAL_BLOCK action={}", action);
            return;
        }
        match action {
            "about" => {
                markhor_core::apps::launch(&[
                    "markhor-settings".into(),
                    "--about-app".into(),
                    "markhor-reminders".into(),
                ]);
                return;
            }
            "commit" => self.commit(),
            "new" => {
                self.clear_form();
                self.editor_open = true;
                self.focus = 1;
                println!("REMINDERS_EDITOR_OPEN mode=new");
            }
            "editor:cancel" => {
                self.editor_open = false;
                self.focus = 0;
                println!("REMINDERS_EDITOR_CLOSE");
            }
            "search:clear" => {
                self.query.set("");
                self.focus = 5;
            }
            "delete" => {
                if let Some(id) = self.selected.take() {
                    self.items.retain(|r| r.id != id);
                    self.save();
                    self.clear_form();
                    self.editor_open = false;
                    self.status = "Reminder deleted".into();
                    println!("REMINDERS_DELETE id={}", id);
                }
            }
            "list:new" => {
                self.dialog = Some(Dialog::prompt("New List", "List name:", "", "list:new"));
            }
            "find" | "field:search" => {
                self.focus = 5;
                if action == "find" {
                    self.query.select_all();
                }
            }
            "field:title" => self.focus = 1,
            "field:notes" => self.focus = 2,
            "field:date" => self.focus = 3,
            "field:time" => self.focus = 4,
            "field:tags" => self.focus = 6,
            "field:subtask" => self.focus = 7,
            "subtask:add" => self.add_subtask(),
            "subtask:focus" => {
                if self.selected.is_some() {
                    self.editor_open = true;
                    self.focus = 7;
                } else {
                    self.status = "Select a reminder to add a subtask".into();
                }
            }
            "cycle:repeat" => {
                self.f_repeat_unit = (self.f_repeat_unit + 1) % 5;
            }
            "cycle:repeat-every" => {
                self.f_repeat_every = self.f_repeat_every % 12 + 1;
            }
            "cycle:list" => {
                let pos = self
                    .lists
                    .iter()
                    .position(|l| l.name == self.f_list)
                    .unwrap_or(0);
                if !self.lists.is_empty() {
                    self.f_list = self.lists[(pos + 1) % self.lists.len()].name.clone();
                }
            }
            "cycle:priority" => {
                self.f_priority = (self.f_priority + 1) % 4;
            }
            "toggle:flag" => {
                self.f_flagged = !self.f_flagged;
            }
            _ => {
                if let Some(f) = action.strip_prefix("filter:") {
                    self.filter = match f {
                        "today" => Filter::Today,
                        "scheduled" => Filter::Scheduled,
                        "flagged" => Filter::Flagged,
                        "completed" => Filter::Completed,
                        "all" => Filter::All,
                        _ => match f.strip_prefix("list:") {
                            Some(n) => Filter::List(n.to_string()),
                            None => match f.strip_prefix("tag:") {
                                Some(n) => Filter::Tag(n.to_string()),
                                None => Filter::All,
                            },
                        },
                    };
                    self.scroll = 0;
                    if let Filter::List(n) = &self.filter {
                        self.f_list = n.clone();
                    }
                } else if let Some(rest) = action.strip_prefix("subtask:toggle:") {
                    if let Some((pid, sid)) = rest.split_once(':') {
                        let (pid, sid) = (pid.to_string(), sid.to_string());
                        self.toggle_subtask(&pid, &sid);
                    }
                } else if let Some(rest) = action.strip_prefix("subtask:delete:") {
                    if let Some((pid, sid)) = rest.split_once(':') {
                        let (pid, sid) = (pid.to_string(), sid.to_string());
                        self.delete_subtask(&pid, &sid);
                    }
                } else if let Some(id) = action.strip_prefix("subtask:new:") {
                    if let Some(r) = self.items.iter().find(|r| r.id == id).cloned() {
                        self.load_form(&r);
                        self.editor_open = true;
                        self.focus = 7;
                        println!("REMINDERS_EDITOR_OPEN mode=subtask");
                    }
                } else if let Some(id) = action.strip_prefix("expand:") {
                    if let Some(r) = self.items.iter_mut().find(|r| r.id == id) {
                        r.expanded = !r.expanded;
                        println!("REMINDERS_EXPAND id={} expanded={}", id, r.expanded);
                    }
                    self.save();
                } else if let Some(id) = action.strip_prefix("toggle:") {
                    let id = id.to_string();
                    self.toggle_done(&id);
                } else if let Some(id) = action.strip_prefix("item:") {
                    if let Some(r) = self.items.iter().find(|r| r.id == id).cloned() {
                        self.load_form(&r);
                        self.editor_open = true;
                        self.focus = 1;
                        println!("REMINDERS_EDITOR_OPEN mode=edit");
                    }
                } else if action.starts_with("edit:") {
                    match self.focus {
                        1 => {
                            self.f_title.edit_action(action, &self.clip, &self.conn);
                        }
                        2 => {
                            self.f_notes.edit_action(action, &self.clip, &self.conn);
                        }
                        3 => {
                            self.f_date.edit_action(action, &self.clip, &self.conn);
                        }
                        4 => {
                            self.f_time.edit_action(action, &self.clip, &self.conn);
                        }
                        5 => {
                            self.query.edit_action(action, &self.clip, &self.conn);
                        }
                        6 => {
                            self.f_tags.edit_action(action, &self.clip, &self.conn);
                        }
                        7 => {
                            self.f_subtask.edit_action(action, &self.clip, &self.conn);
                        }
                        _ => {}
                    }
                }
            }
        }
        self.draw();
    }

    fn open_item_menu(&mut self, id: &str, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        let Some(r) = self.items.iter().find(|r| r.id == id).cloned() else {
            return;
        };
        self.menu_id = Some(id.to_string());
        let prio_items: Vec<MenuItem> =
            [(0, "None"), (1, "Low !"), (2, "Medium !!"), (3, "High !!!")]
                .iter()
                .map(|(v, label)| {
                    MenuItem::checked(label, &format!("ctx:priority:{}", v), r.priority == *v)
                })
                .collect();
        let move_items: Vec<MenuItem> = self
            .lists
            .iter()
            .map(|l| MenuItem::checked(&l.name, &format!("ctx:move:{}", l.name), r.list == l.name))
            .collect();
        let repeat_items: Vec<MenuItem> = [
            (None, "None"),
            (Some(RepeatUnit::Day), "Daily"),
            (Some(RepeatUnit::Week), "Weekly"),
            (Some(RepeatUnit::Month), "Monthly"),
            (Some(RepeatUnit::Year), "Yearly"),
        ]
        .iter()
        .map(|(unit, label)| {
            MenuItem::checked(
                label,
                &format!("ctx:repeat:{}", unit.map(|u| u.as_str()).unwrap_or("none")),
                r.repeat.map(|rep| rep.unit) == *unit,
            )
        })
        .collect();
        self.menu.open(
            &self.conn,
            x,
            y,
            vec![
                MenuItem::new("Edit", "ctx:edit"),
                MenuItem::new(
                    if r.done {
                        "Mark as Not Completed"
                    } else {
                        "Mark as Completed"
                    },
                    "ctx:toggle",
                ),
                MenuItem::new(if r.flagged { "Unflag" } else { "Flag" }, "ctx:flag"),
                MenuItem::new("Add Subtask", "ctx:subtask-add"),
                MenuItem::submenu("Due", vec![
                    MenuItem::new("Today", "ctx:due:today"),
                    MenuItem::new("Tomorrow", "ctx:due:tomorrow"),
                    MenuItem::new("In a Week", "ctx:due:week"),
                    MenuItem::separator(),
                    MenuItem::checked("No Date", "ctx:due:none", r.due.is_none()),
                ]),
                MenuItem::submenu("Priority", prio_items),
                MenuItem::submenu("Repeat", repeat_items),
                MenuItem::submenu("Move to List", move_items),
                MenuItem::separator(),
                MenuItem::new("Delete", "ctx:delete"),
            ],
        );
        println!("REMINDERS_MENU id={}", id);
    }

    fn open_list_menu(&mut self, name: &str, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        let Some(list) = self.lists.iter().find(|l| l.name == name).cloned() else {
            return;
        };
        self.menu_list = Some(name.to_string());
        let colours: Vec<MenuItem> = SWATCHES
            .iter()
            .map(|(cname, _)| {
                MenuItem::checked(
                    cname,
                    &format!("ctx:list-colour:{}", cname),
                    *cname == list.colour,
                )
            })
            .collect();
        self.menu.open(
            &self.conn,
            x,
            y,
            vec![
                MenuItem::new("Rename List", "ctx:list-rename"),
                MenuItem::submenu("Colour", colours),
                MenuItem::separator(),
                MenuItem::new("Delete List", "ctx:list-delete"),
            ],
        );
        println!("REMINDERS_MENU_LIST name={}", name);
    }

    fn menu_action(&mut self, action: &str) {
        match action {
            "ctx:edit" => {
                if let Some(id) = self.menu_id.clone() {
                    self.act(&format!("item:{}", id));
                    return;
                }
            }
            "ctx:toggle" => {
                if let Some(id) = self.menu_id.clone() {
                    self.toggle_done(&id);
                }
            }
            "ctx:flag" => {
                if let Some(id) = self.menu_id.clone() {
                    if let Some(r) = self.items.iter_mut().find(|r| r.id == id) {
                        r.flagged = !r.flagged;
                        println!("REMINDERS_FLAG id={} flagged={}", id, r.flagged);
                    }
                    self.save();
                }
            }
            "ctx:subtask-add" => {
                if let Some(id) = self.menu_id.clone() {
                    self.act(&format!("subtask:new:{}", id));
                    return;
                }
            }
            "ctx:delete" => {
                if let Some(id) = self.menu_id.clone() {
                    self.selected = Some(id);
                    self.act("delete");
                    return;
                }
            }
            "ctx:list-rename" => {
                let name = self.menu_list.clone().unwrap_or_default();
                self.dialog = Some(Dialog::prompt(
                    "Rename List",
                    "List name:",
                    &name,
                    "list:rename",
                ));
            }
            "ctx:list-delete" => {
                let name = self.menu_list.clone().unwrap_or_default();
                self.dialog = Some(Dialog::confirm(
                    "Delete List?",
                    &format!("\"{}\" and all its reminders will be deleted.", name),
                    "list:delete",
                    "Delete",
                ));
            }
            _ => {
                if let Some(choice) = action.strip_prefix("ctx:due:") {
                    if let Some(id) = self.menu_id.clone() {
                        let now = markhor_appkit::now_local();
                        if let Some(r) = self.items.iter_mut().find(|r| r.id == id) {
                            r.due = quick_due(choice, now, r.due);
                            // A new due time re-arms the
                            // notification for it.
                            r.notified = false;
                            println!(
                                "REMINDERS_DUE id={} choice={} due={}",
                                id,
                                choice,
                                r.due.map(|d| format!("{} {}", fmt_date(&d.date), fmt_time(d.h, d.mi)))
                                    .unwrap_or_else(|| "none".into())
                            );
                            if self.selected.as_deref() == Some(id.as_str()) {
                                self.f_date.set(
                                    &r.due.map(|d| fmt_date(&d.date)).unwrap_or_default(),
                                );
                                if let Some(d) = r.due {
                                    self.f_time.set(&fmt_time(d.h, d.mi));
                                }
                            }
                        }
                        self.save();
                    }
                } else if let Some(v) = action.strip_prefix("ctx:priority:") {
                    if let (Some(id), Ok(v)) = (self.menu_id.clone(), v.parse::<i64>()) {
                        if let Some(r) = self.items.iter_mut().find(|r| r.id == id) {
                            r.priority = v;
                        }
                        self.save();
                    }
                } else if let Some(unit) = action.strip_prefix("ctx:repeat:") {
                    if let Some(id) = self.menu_id.clone() {
                        if let Some(r) = self.items.iter_mut().find(|r| r.id == id) {
                            r.repeat = RepeatUnit::parse(unit).map(|u| Repeat {
                                // Keep a custom interval when switching unit.
                                every: r.repeat.map(|rep| rep.every).unwrap_or(1),
                                unit: u,
                                anchor_day: r.repeat.map(|rep| rep.anchor_day)
                                    .filter(|a| *a > 0)
                                    .unwrap_or_else(|| r.due.map(|d| d.date.d).unwrap_or(0)),
                            });
                            println!(
                                "REMINDERS_REPEAT id={} repeat={}",
                                id,
                                repeat_label(r.repeat)
                            );
                            if self.selected.as_deref() == Some(id.as_str()) {
                                self.f_repeat_unit =
                                    r.repeat.map(|rep| rep.unit.cycle_index()).unwrap_or(0);
                                self.f_repeat_every = r.repeat.map(|rep| rep.every).unwrap_or(1);
                            }
                        }
                        self.save();
                    }
                } else if let Some(name) = action.strip_prefix("ctx:move:") {
                    if let Some(id) = self.menu_id.clone() {
                        if let Some(r) = self.items.iter_mut().find(|r| r.id == id) {
                            r.list = name.to_string();
                        }
                        self.save();
                    }
                } else if let Some(colour) = action.strip_prefix("ctx:list-colour:") {
                    if let Some(name) = self.menu_list.clone() {
                        if let Some(l) = self.lists.iter_mut().find(|l| l.name == name) {
                            l.colour = colour.to_string();
                        }
                        self.save();
                        println!("REMINDERS_LIST_COLOUR name={} colour={}", name, colour);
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
                self.picker = None;
                self.f_date.set(&format!("{:04}-{:02}-{:02}", y, mo, d));
                println!("REMINDERS_PICKED date {:04}-{:02}-{:02}", y, mo, d);
            }
            Some(O::Time(hh, mi)) => {
                self.picker = None;
                self.f_time.set(&format!("{:02}:{:02}", hh, mi));
                println!("REMINDERS_PICKED time {:02}:{:02}", hh, mi);
            }
            Some(O::Clear) => {
                self.picker = None;
                self.f_date.set("");
            }
            Some(O::Cancelled) => self.picker = None,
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
        // v0.0.20 Tab traversal across appkit controls.
        if self.dialog.is_none() {
            if let Some(fk) = self.tracker.focus_key(&self.hits, detail, state) {
                match fk {
                    markhor_appkit::FocusKey::Moved(a, kind) => {
                        println!("FOCUS app=reminders action={}", a);
                        if kind == markhor_appkit::HitKind::TextField {
                            self.act(&a);
                        } else {
                            self.focus = 0;
                            self.draw();
                        }
                    }
                    markhor_appkit::FocusKey::Activate(a) => {
                        println!("CONTROL_ACTIVATE app=reminders action={}", a);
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
            // Modal open: only edit shortcuts apply; New/
            // Find/Flag must not act under the sheet.
            if self.editor_open
                && !matches!(letter, 'x' | 'c' | 'v' | 'a' | 'z') {
                return;
            }
            match (letter, common::shift_held(state)) {
                ('n', false) => self.act("new"),
                ('n', true) => self.act("list:new"),
                ('f', false) => self.act("find"),
                ('f', true) => {
                    // Cmd+Shift+F flags the selected reminder.
                    if let Some(id) = self.selected.clone() {
                        self.menu_id = Some(id);
                        self.menu_action("ctx:flag");
                    }
                }
                ('x', _) | ('c', _) | ('v', _) | ('a', _) | ('z', _) => {
                    self.act(&edit_name(letter, state));
                }
                _ => {}
            }
            return;
        }
        if state & (4 | 64) != 0 && key == Key::Delete {
            self.act("delete");
            return;
        }
        match key {
            Key::Enter => {
                if self.focus == 7 {
                    self.add_subtask();
                } else if self.focus == 5 {
                    if let Some(first) = self.visible().first() {
                        let r = first.clone();
                        self.load_form(&r);
                        self.editor_open = true;
                        self.focus = 1;
                    }
                } else if self.editor_open {
                    self.commit();
                }
                self.draw();
            }
            Key::Escape => {
                if self.editor_open {
                    self.editor_open = false;
                    println!("REMINDERS_EDITOR_CLOSE");
                } else if self.focus == 5 {
                    self.query.set("");
                }
                self.focus = 0;
                self.draw();
            }
            Key::Tab => {
                // Modal open: cycle form fields only (never
                // the sidebar search, focus 5, under scrim).
                self.focus = if self.editor_open {
                    match self.focus {
                        1 => 2, 2 => 6, 6 => 3, 3 => 4, 4 => 7,
                        _ => 1,
                    }
                } else if self.focus >= 7 { 1 } else { self.focus + 1 };
                self.draw();
            }
            // v0.0.166: with no field focused, Up/Down
            // scroll the sidebar lists/tags by one row
            // pitch and Home/End jump to its ends (the
            // rows past the fold are keyboard-reachable;
            // a focused field keeps its cursor keys).
            Key::Up | Key::Down | Key::Home | Key::End if self.focus == 0 => {
                let m = self.theme.metrics.clone();
                let pitch = sidebar_pitch(&m);
                match key {
                    Key::Up => self.sidebar_scroll_by(-pitch),
                    Key::Down => self.sidebar_scroll_by(pitch),
                    Key::Home => self.sidebar_scroll_by(i32::MIN / 2),
                    _ => self.sidebar_scroll_by(i32::MAX / 2),
                }
                self.draw();
            }
            _ => {
                if let Some(f) = self.focused_field() {
                    f.key(&key, common::shift_held(state));
                }
                self.draw();
            }
        }
    }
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


/// 2026-12-20 audit S13-115: at 520x380 (and 640x420) with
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
    markhor_appkit::scaled_window_min(f, (680, 1000), (560, 650))
}

fn window_size() -> markhor_appkit::WindowSize {
    let (mw, mh) = window_min();
    markhor_appkit::WindowSize::new(mw, mh)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--check") {
        let (lists, mut items) = load_store();
        let fired = fire_due(&lists, &mut items);
        println!("REMINDERS_CHECK fired={}", fired);
        return;
    }
    if args.iter().any(|a| a == "--list") {
        let (lists, items) = load_store();
        for l in &lists {
            println!("LIST {} colour={}", l.name, l.colour);
        }
        for r in &items {
            let subs_done = r.subtasks.iter().filter(|s| s.done).count();
            println!(
                "{} | {} | list={} priority={} flagged={} done={} due={} tags={} repeat={} subtasks={}/{} expanded={}",
                r.id,
                r.title,
                r.list,
                r.priority,
                r.flagged,
                r.done,
                r.due
                    .map(|d| format!("{} {}", fmt_date(&d.date), fmt_time(d.h, d.mi)))
                    .unwrap_or_else(|| "none".into()),
                if r.tags.is_empty() {
                    "none".to_string()
                } else {
                    format_tags(&r.tags)
                },
                repeat_label(r.repeat),
                subs_done,
                r.subtasks.len(),
                r.expanded
            );
            for s in &r.subtasks {
                println!(
                    "SUBTASK parent={} id={} done={} title={}",
                    r.id, s.id, s.done, s.title
                );
            }
        }
        println!(
            "REMINDERS_LIST_OK lists={} items={}",
            lists.len(),
            items.len()
        );
        return;
    }
    let theme = LiveTheme::new();
    // v0.0.164: default size/position capped to the
    // work area (see default_geometry); an explicit
    // MARKHOR_REMINDERS_GEOMETRY override still wins inside
    // open_window.
    // Hold the probe connection until the real window
    // is open: dropping the server's only client makes
    // X reset, and the reconnect racing that reset
    // panicked ("failed to read whole buffer",
    // reproduced 2026-12-19).
    let probe_conn = markhor_x11::connect().ok();
    let default_geo = match &probe_conn {
        Some((probe, screen)) => {
            let screen = *screen;
            let (sw, sh) = markhor_x11::screen_size(&probe, screen);
            let cfg = markhor_core::read_toml_json(&markhor_core::config_file("dock.toml"));
            default_geometry(
                sw as i32,
                sh as i32,
                &theme.metrics,
                cfg.get("icon_size").and_then(|i| i.as_i64()).map(|i| i as i32),
                cfg.get("autohide").and_then(|b| b.as_bool()).unwrap_or(false),
            )
        }
        None => (110, 70, 900, 620),
    };
    let (conn, win, w, h) = markhor_appkit::open_window_sized(
        "markhor-reminders",
        "Reminders",
        "MARKHOR_REMINDERS_GEOMETRY",
        default_geo,
        window_size(),
    );
    drop(probe_conn);
    let (menu, clip) = markhor_appkit::menu_and_clipboard(&conn);
    let (lists, items) = load_store();
    let count = items.len();
    let mut app = Rem {
        icons: markhor_render::IconCache::new(&theme.theme.icon_theme.clone()),
        conn,
        win,
        w,
        h,
        theme,
        hits: Hits::default(),
        tracker: markhor_appkit::HoverTracker::new(),
        scroll: 0,
        sb_drag: None,
        side_scroll: 0,
        side_sb_drag: None,
        last_scroll: std::time::Instant::now(),
        lists,
        items,
        filter: Filter::Today,
        selected: None,
        query: Field::default(),
        f_title: Field::default(),
        f_notes: Field::default(),
        f_date: Field::default(),
        f_time: Field::new("09:00"),
        f_list: "Reminders".into(),
        f_priority: 0,
        f_flagged: false,
        f_tags: Field::default(),
        f_subtask: Field::default(),
        f_repeat_unit: 0,
        f_repeat_every: 1,
        focus: 0,
        editor_open: false,
        status: String::new(),
        last_check: std::time::Instant::now(),
        scene: markhor_render::scene::Scene::new(),
        hits_painted: false,
        lines_log: Vec::new(),
        menu,
        clip,
        menu_id: None,
        menu_list: None,
        dialog: None,
        picker: None,
    };
    app.clear_form();
    // Land on Today when something is due, else All (macOS opens
    // on the last list; Today-empty is a dead first impression).
    if app.visible().is_empty() {
        app.filter = Filter::All;
    }
    app.draw();
    markhor_appkit::appmenu::publish(&app.conn, app.win, &app.menubar());
    println!("REMINDERS_READY items={} lists={}", count, app.lists.len());
    markhor_core::log("markhor-reminders", "REMINDERS_READY");
    loop {
        if app.theme.poll() {
            { let (mw, mh) = window_min();
              markhor_appkit::set_size_hints(&app.conn, app.win, window_size());
              if app.w < mw || app.h < mh { let _ = app.conn.configure_window(app.win, &x11rb::protocol::xproto::ConfigureWindowAux::new().width(app.w.max(mw) as u32).height(app.h.max(mh) as u32)); } }
            app.icons.set_theme(&app.theme.theme.icon_theme.clone());
            app.draw();
        }
        if app.last_check.elapsed().as_secs() >= 20 {
            app.last_check = std::time::Instant::now();
            let lists = app.lists.clone();
            let fired = fire_due(&lists, &mut app.items);
            if fired > 0 {
                app.status = format!("{} reminder(s) due — notification sent", fired);
                app.draw();
            }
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
                    }
                }
            }
            Event::MotionNotify(e) => {
                app.tracker.pointer = Some((e.event_x as i32, e.event_y as i32));
                app.tracker
                    .apply_cursor(&app.conn, app.win, &app.hits, &app.theme.theme);
                // v0.0.72: scrollbar thumb drag scrolls live
                // 1:1 (grab offset preserved, no jump).
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_scroll = std::time::Instant::now();
                    if next != app.scroll {
                        app.scroll = next;
                        println!("REMINDERS_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                // v0.0.166: sidebar thumb drag, same 1:1
                // grab-offset contract.
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.side_sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_scroll = std::time::Instant::now();
                    if next != app.side_scroll {
                        app.side_scroll = next;
                        println!("REMINDERS_SIDE_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
            }
            Event::ButtonRelease(e) => {
                if e.detail == 1 {
                    if let Some((_, _, _, _, max_off)) = app.sb_drag.take() {
                        app.last_scroll = std::time::Instant::now();
                        println!("REMINDERS_SB_DRAG_END offset={} max={}", app.scroll, max_off);
                        app.draw();
                    }
                    if let Some((_, _, _, _, max_off)) = app.side_sb_drag.take() {
                        app.last_scroll = std::time::Instant::now();
                        println!("REMINDERS_SIDE_SB_DRAG_END offset={} max={}", app.side_scroll, max_off);
                        app.draw();
                    }
                }
            }
            Event::ButtonPress(e) => {
                app.tracker.focused = None;
                let (x, y) = (e.event_x as i32, e.event_y as i32);
                if e.detail == 4 || e.detail == 5 {
                    let d = markhor_appkit::wheel_delta(e.detail, 3.0, app.theme.metrics.scroll_factor());
                    let lay = app.layout(&app.theme.metrics.clone());
                    if x >= lay.sw {
                        // v0.0.72: clamped at both ends (was
                        // clamped only at the top, so wheeling
                        // down ran past the end).
                        let max_off = (app.visible().len() as i32
                            - list_visible_rows(app.h, &app.theme.metrics, lay.form_h)).max(0);
                        app.scroll = (app.scroll + d).clamp(0, max_off);
                        app.last_scroll = std::time::Instant::now();
                        println!("REMINDERS_SCROLL offset={} max={}", app.scroll, max_off);
                    } else if app.dialog.is_none() {
                        // v0.0.166: wheel over the sidebar
                        // scrolls the lists/tags section
                        // (3 row pitches per notch, clamped;
                        // a modal dialog owns the window).
                        let pitch = sidebar_pitch(&app.theme.metrics);
                        app.sidebar_scroll_by(d * pitch);
                    }
                    app.draw();
                } else if e.detail == 3 {
                    if let Some(action) = app.hits.at(x, y) {
                        // Subtask/expand hits carry the parent id too.
                        let parent = action
                            .strip_prefix("item:")
                            .or_else(|| action.strip_prefix("toggle:"))
                            .or_else(|| action.strip_prefix("expand:"))
                            .or_else(|| action.strip_prefix("subtask:new:"))
                            .or_else(|| {
                                action
                                    .strip_prefix("subtask:toggle:")
                                    .or_else(|| action.strip_prefix("subtask:delete:"))
                                    .and_then(|rest| rest.split(':').next())
                            });
                        if let Some(id) = parent {
                            let id = id.to_string();
                            app.open_item_menu(&id, e.root_x as i32, e.root_y as i32);
                        } else if let Some(name) = action.strip_prefix("filter:list:") {
                            let name = name.to_string();
                            app.open_list_menu(&name, e.root_x as i32, e.root_y as i32);
                        }
                    }
                    app.draw();
                } else if e.detail == 1 && app.picker.is_some() {
                    let outcome = {
                        let m = app.theme.metrics.clone();
                        app.picker.as_mut().and_then(|(p, _)| {
                            p.press(x, y, app.w, app.h, &m)
                        })
                    };
                    app.picker_outcome(outcome);
                } else if e.detail == 1 && (app.sidebar_scrollbar_press(x, y) || app.list_scrollbar_press(x, y)) {
                    // v0.0.72: scrollbar gutter before row hits.
                } else if e.detail == 1 {
                    if let Some(action) = app.hits.at(x, y) {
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

    fn dt(y: i32, m: u32, d: u32, h: u32, mi: u32) -> DateTime {
        DateTime {
            date: markhor_appkit::Date { y, m, d },
            h,
            mi,
            s: 0,
        }
    }

    fn rep(every: u32, unit: RepeatUnit) -> Repeat {
        Repeat { every, unit, anchor_day: 0 }
    }

    fn sample() -> Reminder {
        Reminder {
            id: "r1".into(),
            title: "Pay rent".into(),
            due: Some(dt(2026, 12, 9, 18, 30)),
            done: false,
            notified: false,
            list: "Home".into(),
            priority: 3,
            flagged: true,
            notes: "via bank".into(),
            subtasks: vec![
                Subtask {
                    id: "s1".into(),
                    title: "Check balance".into(),
                    done: true,
                },
                Subtask {
                    id: "s2".into(),
                    title: "Transfer".into(),
                    done: false,
                },
            ],
            tags: vec!["home".into(), "money".into()],
            repeat: Some(rep(2, RepeatUnit::Week)),
            expanded: false,
        }
    }

    #[test]
    fn priority_and_flag_roundtrip_shape() {
        let r = sample();
        let v = reminder_to_json(&r);
        assert_eq!(v["priority"], 3);
        assert_eq!(v["flagged"], true);
        assert_eq!(v["due_date"], "2026-12-09");
    }

    #[test]
    fn json_roundtrip_with_subtasks_tags_repeat() {
        let r = sample();
        let back = reminder_from_json(&reminder_to_json(&r));
        assert_eq!(back, r);
    }

    #[test]
    fn old_json_without_new_keys_loads() {
        // Pre-v0.0.22 store item: no subtasks/tags/repeat/expanded.
        let v = serde_json::json!({
            "id": "old1", "title": "Old", "due_date": "2026-12-09",
            "due_time": "09:00", "done": false, "notified": true,
            "list": "Reminders", "priority": 1, "flagged": false,
            "notes": ""
        });
        let r = reminder_from_json(&v);
        assert_eq!(r.title, "Old");
        assert_eq!(r.due, Some(dt(2026, 12, 9, 9, 0)));
        assert!(r.subtasks.is_empty());
        assert!(r.tags.is_empty());
        assert_eq!(r.repeat, None);
        assert!(r.expanded);
    }

    #[test]
    fn parse_tags_forms() {
        assert_eq!(
            parse_tags("#work, home urgent"),
            vec!["work", "home", "urgent"]
        );
        assert_eq!(parse_tags("#Work #work,HOME"), vec!["work", "home"]);
        assert_eq!(parse_tags(""), Vec::<String>::new());
        assert_eq!(format_tags(&parse_tags("#a b")), "#a #b");
    }

    #[test]
    fn r140_monthly_anchor_no_drift() {
        let monthly31 = Repeat { every: 1, unit: RepeatUnit::Month, anchor_day: 31 };
        let feb = advance_once(dt(2026, 1, 31, 9, 0), monthly31);
        assert_eq!(feb, dt(2026, 2, 28, 9, 0));
        assert_eq!(advance_once(feb, monthly31), dt(2026, 3, 31, 9, 0),
            "anchored: back to the 31st, not stuck on the 28th");
        let yearly29 = Repeat { every: 1, unit: RepeatUnit::Year, anchor_day: 29 };
        let y25 = advance_once(dt(2024, 2, 29, 9, 0), yearly29);
        assert_eq!(y25, dt(2025, 2, 28, 9, 0));
        assert_eq!(advance_once(advance_once(advance_once(y25, yearly29), yearly29), yearly29),
            dt(2028, 2, 29, 9, 0), "leap day returns");
    }

    #[test]
    fn repeat_daily_weekly_custom() {
        assert_eq!(
            advance_once(dt(2026, 12, 31, 9, 0), rep(1, RepeatUnit::Day)),
            dt(2027, 1, 1, 9, 0)
        );
        assert_eq!(
            advance_once(dt(2026, 12, 9, 9, 0), rep(1, RepeatUnit::Week)),
            dt(2026, 12, 16, 9, 0)
        );
        assert_eq!(
            advance_once(dt(2026, 12, 9, 9, 0), rep(3, RepeatUnit::Day)),
            dt(2026, 12, 12, 9, 0)
        );
        assert_eq!(
            advance_once(dt(2026, 12, 9, 9, 0), rep(2, RepeatUnit::Week)),
            dt(2026, 12, 23, 9, 0)
        );
    }

    #[test]
    fn repeat_monthly_yearly_clamp() {
        // Jan 31 -> Feb 28 (2026 not a leap year), Feb 29 in 2024.
        assert_eq!(
            advance_once(dt(2026, 1, 31, 9, 0), rep(1, RepeatUnit::Month)),
            dt(2026, 2, 28, 9, 0)
        );
        assert_eq!(
            advance_once(dt(2024, 1, 31, 9, 0), rep(1, RepeatUnit::Month)),
            dt(2024, 2, 29, 9, 0)
        );
        // Custom: every 2 months from Jan 31 lands Mar 31.
        assert_eq!(
            advance_once(dt(2026, 1, 31, 9, 0), rep(2, RepeatUnit::Month)),
            dt(2026, 3, 31, 9, 0)
        );
        // Dec -> Jan year rollover.
        assert_eq!(
            advance_once(dt(2026, 12, 15, 9, 0), rep(1, RepeatUnit::Month)),
            dt(2027, 1, 15, 9, 0)
        );
        // Feb 29 yearly -> Feb 28.
        assert_eq!(
            advance_once(dt(2024, 2, 29, 9, 0), rep(1, RepeatUnit::Year)),
            dt(2025, 2, 28, 9, 0)
        );
        assert_eq!(
            advance_once(dt(2026, 6, 15, 9, 0), rep(2, RepeatUnit::Year)),
            dt(2028, 6, 15, 9, 0)
        );
    }

    #[test]
    fn next_occurrence_skips_overdue_and_advances_early() {
        // Overdue daily: Jan 1 09:00, completed Jan 10 10:00 ->
        // Jan 11 09:00 (missed occurrences skipped).
        assert_eq!(
            next_occurrence(
                dt(2026, 1, 1, 9, 0),
                rep(1, RepeatUnit::Day),
                dt(2026, 1, 10, 10, 0)
            ),
            dt(2026, 1, 11, 9, 0)
        );
        // Completed early (due tomorrow): still one full step.
        assert_eq!(
            next_occurrence(
                dt(2026, 1, 11, 9, 0),
                rep(1, RepeatUnit::Day),
                dt(2026, 1, 10, 10, 0)
            ),
            dt(2026, 1, 12, 9, 0)
        );
        // Monthly overdue across the clamp.
        assert_eq!(
            next_occurrence(
                dt(2026, 1, 31, 9, 0),
                rep(1, RepeatUnit::Month),
                dt(2026, 3, 1, 10, 0)
            ),
            dt(2026, 3, 28, 9, 0)
        );
    }

    #[test]
    fn completing_parent_completes_subtasks_uncomplete_leaves() {
        let mut r = sample();
        r.repeat = None;
        assert_eq!(toggle_reminder(&mut r, dt(2026, 12, 1, 9, 0)), None);
        assert!(r.done);
        assert!(r.subtasks.iter().all(|s| s.done));
        // Uncompleting leaves subtasks as they are.
        assert_eq!(toggle_reminder(&mut r, dt(2026, 12, 1, 9, 0)), None);
        assert!(!r.done);
        assert!(r.subtasks.iter().all(|s| s.done));
    }

    #[test]
    fn completing_repeating_reschedules_same_item() {
        let mut r = sample(); // every 2 weeks, due 2026-12-09 18:30
        r.notified = true;
        let next = toggle_reminder(&mut r, dt(2026, 12, 9, 19, 0));
        assert_eq!(next, Some(dt(2026, 12, 23, 18, 30)));
        assert_eq!(r.due, Some(dt(2026, 12, 23, 18, 30)));
        assert!(!r.done);
        assert!(!r.notified);
        // Subtasks reset for the new occurrence.
        assert!(r.subtasks.iter().all(|s| !s.done));
    }

    #[test]
    fn repeat_labels() {
        assert_eq!(repeat_label(None), "none");
        assert_eq!(repeat_label(Some(rep(1, RepeatUnit::Day))), "daily");
        assert_eq!(repeat_label(Some(rep(1, RepeatUnit::Month))), "monthly");
        assert_eq!(
            repeat_label(Some(rep(3, RepeatUnit::Week))),
            "every-3-weeks"
        );
    }

    #[test]
    fn default_geometry_clears_dock_band() {
        let m = markhor_theme::Metrics::default();
        // Roomy screen: preferred geometry unchanged.
        assert_eq!(default_geometry(1280, 800, &m, None, false), (110, 70, 900, 620));
        // 720p (owner video): height capped to the work
        // area (Phase 6 panel 25 / dock padding 4: bottom
        // 636, Dock top 648) — fully clear.
        let (x, y, w, h) = default_geometry(1280, 720, &m, None, false);
        assert_eq!((x, y, w, h), (110, 53, 900, 583));
        let dock_top = 720 - (m.dock_icon_size + 2 * m.dock_padding + 10) - m.dock_bottom_margin;
        assert!(y + h <= dock_top - m.spacing_md);
        assert!(y + h - LIST_FORM_H + FORM_ADD_Y + m.button_height <= dock_top);
        // Bigger Dock icon in dock.toml shrinks further.
        let (_, y2, _, h2) = default_geometry(1280, 720, &m, Some(72), false);
        assert!(h2 < h && y2 + h2 <= 720 - (72 + 2 * m.dock_padding + 10) - m.dock_bottom_margin);
        // Autohide Dock reserves nothing: full height.
        assert_eq!(default_geometry(1280, 720, &m, None, true).3, 620);
        // Narrow screen: width capped inside margins.
        let (x3, _, w3, _) = default_geometry(800, 800, &m, None, false);
        assert!(x3 >= m.spacing_lg && x3 + w3 <= 800 - m.spacing_lg);
    }

    #[test]
    fn list_scrollbar_geometry_and_drag_math() {
        // 900x620 window, base form 268: whole rows only
        // (v0.0.165), 5 visible at large pitch 54, 20
        // reminders -> max offset 15, track 53..344,
        // thumb h=72, page = 5 rows.
        let m = markhor_theme::Metrics::default();
        assert_eq!(list_visible_rows(620, &m, LIST_FORM_H), 5);
        assert!(list_scrollbar(900, 620, 5, 0, &m, LIST_FORM_H).is_none());
        assert!(list_scrollbar(900, 620, 0, 0, &m, LIST_FORM_H).is_none());
        let sb = list_scrollbar(900, 620, 20, 0, &m, LIST_FORM_H).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (890, 53, 291));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off, sb.page), (53, 72, 15, 5));
        // Shorter window: 4 visible rows, max offset 16.
        let sb2 = list_scrollbar(900, 562, 20, 0, &m, LIST_FORM_H).unwrap();
        assert_eq!((sb2.track_y, sb2.max_off, sb2.page), (53, 16, 4));
        // Stacked form (narrow + large text) leaves one
        // whole row at 720p height.
        assert_eq!(list_visible_rows(572, &m, 438), 1);
        // Grab at thumb centre: no jump, half travel
        // lands at half the offset, ends clamp.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(89, 36, 53, 291, 72, 15), 0);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(198, 36, 53, 291, 72, 15), 7);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 36, 53, 291, 72, 15), 15);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 36, 53, 291, 72, 15), 0);
        let end = list_scrollbar(900, 620, 20, 15, &m, LIST_FORM_H).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 53 + 291);
        // Track click pages one viewport of rows, or jumps.
        assert_eq!(markhor_appkit::scrollbar_click_scroll(334, 53, 291, 0, 15, 5, false), 5);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(60, 53, 291, 8, 15, 5, false), 3);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(198, 53, 291, 0, 15, 5, true), 7);
    }

    /// Measured-ink fixtures approximating the proof
    /// font at the default size and at font_size 17
    /// (pango points: ink ~1.33x the nominal size).
    fn needs_default() -> LabelNeeds {
        LabelNeeds {
            tile: 69, my_lists: 54, add_list: 59, repeat: 115,
            every: 63, tags_ph: 144, due: 28, date: 104,
            time: 52, list: 75, priority: 128, flagged: 56,
            subtask_btn: 91, subtask_ph: 89, update: 51,
            delete: 44, new: 31, status: 0, status_line_h: 18,
        }
    }

    fn needs_17() -> LabelNeeds {
        LabelNeeds {
            tile: 104, my_lists: 80, add_list: 91, repeat: 179,
            every: 99, tags_ph: 225, due: 43, date: 160,
            time: 84, list: 116, priority: 200, flagged: 89,
            subtask_btn: 141, subtask_ph: 139, update: 81,
            delete: 69, new: 49, status: 120, status_line_h: 27,
        }
    }

    #[test]
    fn layout_default_geometry_kept_date_field_widens() {
        let m = markhor_theme::Metrics::default();
        let l = reminders_layout(&m, 900, &needs_default(), false);
        assert_eq!((l.sw, l.tile_w, l.tile_inset), (252, 107, 14));
        assert_eq!((l.add_list_x, l.add_list_w), (156, 82));
        assert_eq!((l.px, l.pw, l.form_h), (276, 600, LIST_FORM_H));
        assert_eq!((l.tags_w, l.repeat_x, l.repeat_w), (338, 346, 150));
        assert_eq!((l.every_x, l.every_w), (504, 96));
        // Date field widens past the old 120 so the
        // YYYY-MM-DD placeholder fits whole even at the
        // default size; time/list shift with it.
        assert_eq!((l.date_x, l.date_w), (40, 154));
        assert_eq!((l.time_x, l.time_w, l.list_x, l.list_w), (202, 102, 332, 140));
        assert_eq!((l.prio_w, l.flag_x, l.flag_w), (170, 178, 110));
        assert_eq!((l.subtask_field_w, l.subtask_btn_x, l.subtask_btn_w), (482, 490, 110));
        assert_eq!((l.add_y, l.add_w), (FORM_ADD_Y, 120));
        assert!(l.min_slack >= 0 && l.tile_slack > 0);
    }

    #[test]
    fn layout_font17_labels_fit_whole() {
        let m = markhor_theme::Metrics::default();
        let l = reminders_layout(&m, 900, &needs_17(), false);
        // Tile inset yields, sidebar widens for
        // Scheduled/Completed; form controls widen for
        // their worst-case labels; nothing stacks and
        // the form height is unchanged at 900 wide.
        assert_eq!((l.sw, l.tile_w, l.tile_inset, l.tile_slack), (278, 120, 8, 0));
        assert_eq!((l.px, l.pw, l.form_h), (302, 574, LIST_FORM_H));
        assert_eq!((l.add_list_x, l.add_list_w), (157, 107));
        assert_eq!((l.tags_w, l.repeat_x, l.repeat_w, l.every_w), (248, 256, 195, 115));
        assert_eq!((l.date_x, l.date_w, l.time_x, l.time_w), (51, 210, 269, 134));
        assert_eq!((l.list_x, l.list_w), (431, 140));
        assert_eq!((l.prio_w, l.flag_x, l.flag_w), (216, 224, 110));
        assert_eq!((l.subtask_field_w, l.subtask_btn_w), (409, 157));
        assert_eq!((l.add_y, l.status_row), (FORM_ADD_Y, false));
        assert!(l.min_slack >= 0);
    }

    #[test]
    fn layout_narrow_stacks_rows_form_grows_up() {
        let m = markhor_theme::Metrics::default();
        // Narrow + default text: tags and list rows stack.
        let l = reminders_layout(&m, 640, &needs_default(), false);
        assert_eq!((l.sw, l.pw, l.form_h), (252, 340, 336));
        assert_eq!(l.tags_w, 340);
        assert!(l.list_y > l.due_y + 1);
        assert!(l.min_slack >= 0);
        // Narrow + font_size 17: tags/repeat/every, due,
        // priority/flag and subtask rows all stack; the
        // Add row stays at the form bottom.
        let l = reminders_layout(&m, 640, &needs_17(), false);
        assert_eq!((l.sw, l.pw, l.form_h), (278, 314, 438));
        assert!(l.every_y > l.repeat_y && l.flag_y > l.prio_y);
        assert!(l.subtask_btn_y > l.subtask_y + 1);
        assert_eq!(l.add_y + m.button_height + 14, l.form_h);
        assert!(l.min_slack >= 0);
        // Editing in the narrow pane stacks Delete/New
        // below Update instead of overflowing.
        let l = reminders_layout(&m, 640, &needs_17(), true);
        assert_eq!(l.form_h, 472);
        assert!(l.delnew_y > l.add_y);
        assert!(l.min_slack >= 0);
    }

    #[test]
    fn layout_status_row_when_it_cannot_sit_beside_add() {
        let m = markhor_theme::Metrics::default();
        let mut n = needs_17();
        n.status = 500;
        let l = reminders_layout(&m, 900, &n, true);
        assert!(l.status_row);
        assert_eq!((l.status_y, l.add_y, l.form_h), (228, 262, 302));
        // A very long status wraps: 3 measured lines.
        n.status = 1200;
        let l = reminders_layout(&m, 900, &n, true);
        assert!(l.status_row);
        assert_eq!((l.add_y, l.form_h), (309, 349));
    }


    #[test]
    fn sidebar_scroll_geometry_many_lists_tags() {
        let m = markhor_theme::Metrics::default();
        // 720p window (h=572): rows viewport 314..564,
        // pitch = sidebar_row_height + spacing_xs = 36.
        assert_eq!(sidebar_pitch(&m), 36);
        // Few lists/tags fit: no scroll, no thumb.
        let g = sidebar_geom(252, 572, 2, 1, 0, &m);
        assert_eq!((g.top, g.view_h, g.content_h, g.max_off, g.thumb_h), (314, 250, 144, 0, 0));
        // 14 lists + 6 tags overflow: content 756, max
        // offset 506, thumb is the visible fraction.
        let g = sidebar_geom(252, 572, 14, 6, 0, &m);
        assert_eq!((g.content_h, g.max_off, g.track_x, g.thumb_y, g.thumb_h, g.page),
                   (756, 506, 242, 314, 82, 250));
        // Bottom: thumb ends exactly at the viewport
        // bottom and the last tag row is inside it.
        let end = sidebar_geom(252, 572, 14, 6, 506, &m);
        assert_eq!(end.thumb_y + end.thumb_h, g.top + g.view_h);
        let last_tag_bottom = 14 * 36 + SIDEBAR_TAGS_HEADER_H + 6 * 36;
        assert!(last_tag_bottom - 506 <= g.view_h);
        // Offset clamps in the geometry (past-end and
        // negative offsets paint the end/start thumb).
        assert_eq!(sidebar_geom(252, 572, 14, 6, 9999, &m).thumb_y, end.thumb_y);
        assert_eq!(sidebar_geom(252, 572, 14, 6, -50, &m).thumb_y, 314);
        // Drag: grab at thumb centre, no jump; ends clamp.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(355, 41, 314, 250, 82, 506), 0);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 41, 314, 250, 82, 506), 506);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 41, 314, 250, 82, 506), 0);
        // Track click pages one viewport or jumps.
        assert_eq!(markhor_appkit::scrollbar_click_scroll(560, 314, 250, 0, 506, 250, false), 250);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(320, 314, 250, 506, 506, 250, false), 256);
    }

    #[test]
    fn sidebar_reveal_created_list_and_clamp() {
        let m = markhor_theme::Metrics::default();
        // New 14th list appended past the fold: reveal
        // scrolls the minimum amount (row 468..500 into
        // the 250 viewport -> offset 250).
        assert_eq!(sidebar_reveal_list(13, 14, 6, 572, 0, &m), 250);
        // Already visible: offset unchanged.
        assert_eq!(sidebar_reveal_list(7, 14, 6, 572, 250, &m), 250);
        // Revealing the first list from the bottom goes
        // back to the top; everything fitting stays 0.
        assert_eq!(sidebar_reveal_list(0, 14, 6, 572, 506, &m), 0);
        assert_eq!(sidebar_reveal_list(1, 2, 1, 572, 0, &m), 0);
        // Shorter window: max offset grows, reveal
        // still lands the row inside the viewport.
        let off = sidebar_reveal_list(13, 14, 6, 440, 0, &m);
        let g = sidebar_geom(252, 440, 14, 6, off, &m);
        assert!(13 * 36 >= off && 13 * 36 + m.sidebar_row_height <= off + g.view_h);
    }

    #[test]
    fn quick_due_choices() {
        let now = dt(2026, 12, 31, 15, 30);
        // Keeps the existing time of day; crosses the year.
        let existing = Some(dt(2026, 12, 20, 18, 45));
        assert_eq!(quick_due("today", now, existing), Some(dt(2026, 12, 31, 18, 45)));
        assert_eq!(quick_due("tomorrow", now, existing), Some(dt(2027, 1, 1, 18, 45)));
        assert_eq!(quick_due("week", now, existing), Some(dt(2027, 1, 7, 18, 45)));
        // No prior due date: 09:00 default. None clears.
        assert_eq!(quick_due("tomorrow", now, None), Some(dt(2027, 1, 1, 9, 0)));
        assert_eq!(quick_due("none", now, existing), None);
    }

    #[test]
    fn natural_time_rejects_bad_ampm_and_repeat_every_clamped() {
        assert_eq!(parse_natural_time("13pm"), None);
        assert_eq!(parse_natural_time("0pm"), None);
        assert_eq!(parse_natural_time("12pm"), Some((12, 0)));
        assert_eq!(parse_natural_time("12am"), Some((0, 0)));
        let v = serde_json::json!({"title":"x","repeat":{"every":4294967295u64,"unit":"year"}});
        assert_eq!(reminder_from_json(&v).repeat.unwrap().every, 999);
    }

    #[test]
    fn natural_title_dates() {
        // 2026-12-29 is a Tuesday.
        let now = dt(2026, 12, 29, 10, 0);
        assert_eq!(
            parse_natural_title("Call Sam tomorrow 9am", now),
            ("Call Sam".into(), Some(dt(2026, 12, 30, 9, 0)))
        );
        assert_eq!(
            parse_natural_title("Pay rent in 3 days", now),
            ("Pay rent".into(), Some(dt(2027, 1, 1, 9, 0)))
        );
        assert_eq!(
            parse_natural_title("Dentist next friday 18:30", now),
            ("Dentist".into(), Some(dt(2027, 1, 1, 18, 30)))
        );
        assert_eq!(
            parse_natural_title("Standup today 5pm", now),
            ("Standup".into(), Some(dt(2026, 12, 29, 17, 0)))
        );
        assert_eq!(
            parse_natural_title("Renew passport in a week", now),
            ("Renew passport".into(), Some(dt(2027, 1, 5, 9, 0)))
        );
        // Same weekday name = next week, never today.
        assert_eq!(
            parse_natural_title("Gym tuesday", now).1,
            Some(dt(2027, 1, 5, 9, 0))
        );
        // No phrase / phrase-only titles stay untouched.
        assert_eq!(parse_natural_title("Buy milk", now), ("Buy milk".into(), None));
        assert_eq!(parse_natural_title("tomorrow", now), ("tomorrow".into(), None));
        assert_eq!(
            parse_natural_title("Meeting notes 2026", now),
            ("Meeting notes 2026".into(), None)
        );
    }

    #[test]
    fn modal_sheet_centred_in_window_not_list_pane() {
        // r300fix3: sheet capped at 520 however wide the
        // window is (was pane width + 24 = 612 at 900,
        // read as stretched), centred in the window.
        assert_eq!(modal_form_pw(900), 496);
        assert_eq!(modal_form_pw(1600), 496);
        let (x, y, sw, sh, dx, dy) =
            modal_sheet_geom(900, 620, 288, modal_form_pw(900), 292);
        assert_eq!((sw, sh), (520, 328)); // +12: 16 above header Cancel
        assert_eq!(x, (900 - sw) / 2);
        assert_eq!(y, (620 - sh) / 2);
        assert!(x < 288, "sheet overlaps sidebar: modal, not pane card");
        // Hit offset: form origin + (dx,dy) = sheet inner origin.
        assert_eq!(288 - 12 + dx, x);
        assert_eq!(620 - 292 - 28 + dy, y);
        // Narrow windows shrink responsively to the
        // 8 px margin, still centred, never past an edge.
        assert_eq!(modal_form_pw(480), 440);
        let (x2, y2, sw2, ..) =
            modal_sheet_geom(480, 400, 200, modal_form_pw(480), 292);
        assert_eq!((x2, sw2), (8, 464));
        assert!(y2 >= 8 && x2 + sw2 <= 480 - 8);
        assert_eq!(modal_form_pw(320), 280);
        let (x3, _, sw3, ..) =
            modal_sheet_geom(320, 400, 200, modal_form_pw(320), 292);
        assert_eq!((x3, sw3), (8, 304));
    }

    #[test]
    fn modal_form_reflows_inside_capped_width() {
        let m = markhor_theme::Metrics::default();
        // Default text at the 496 cap: every row still
        // fits on one line, form height unchanged, and
        // no row ends past the capped width.
        let l = reminders_layout_pw(&m, 900, &needs_default(), false,
            Some(modal_form_pw(900)));
        assert_eq!((l.pw, l.form_h), (496, LIST_FORM_H));
        assert_eq!(l.tags_w, 496 - 150 - 96 - 16);
        assert!(l.list_x + l.list_w <= 496);
        assert!(l.every_x + l.every_w <= 496);
        assert!(l.subtask_btn_x + l.subtask_btn_w <= 496);
        assert!(l.min_slack >= 0);
        // Sidebar geometry is the window's, untouched
        // by the form cap.
        assert_eq!((l.sw, l.px), (252, 276));
        // Large text at the cap: rows stack (form grows)
        // instead of overflowing the sheet.
        let big = reminders_layout_pw(&m, 900, &needs_17(), false,
            Some(modal_form_pw(900)));
        assert_eq!(big.pw, 496);
        assert!(big.form_h > LIST_FORM_H);
        assert!(big.every_x + big.every_w <= 496);
        assert!(big.list_x + big.list_w <= 496);
        assert!(big.flag_x + big.flag_w <= 496);
        assert!(big.subtask_btn_x + big.subtask_btn_w <= 496);
        assert!(big.min_slack >= 0);
    }
}
