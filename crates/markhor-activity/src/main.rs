// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-activity — Activity (r100fix1, own app).
//!
//! The macOS Activity Monitor equivalent Markhor was
//! missing. Real /proc data: per-process CPU (delta
//! sampled), memory, user, state; system CPU/memory
//! header; sort, search, and Quit Process (SIGTERM,
//! confirmed) for processes the user owns.

use std::collections::HashMap;

use x11rb::connection::Connection as _;
use x11rb::protocol::Event;

use markhor_appkit::{Hits, Key};
use markhor_theme::LiveTheme;

#[derive(Clone)]
struct Proc {
    pid: i32,
    name: String,
    user: String,
    cpu: f64,
    mem_mb: f64,
    state: String,
    ticks: u64,
    /// R162: /proc starttime — (pid, start) is the real
    /// identity; pid alone is reused.
    start: u64,
}

fn user_name(uid: u32) -> String {
    if let Ok(passwd) = std::fs::read_to_string("/etc/passwd") {
        for line in passwd.lines() {
            let parts: Vec<&str> = line.split(':').collect();
            if parts.len() > 2 && parts[2].parse::<u32>() == Ok(uid) {
                return parts[0].to_string();
            }
        }
    }
    uid.to_string()
}

/// R119: /proc stat comm is truncated to 15 chars by the
/// kernel ("markhor-activit", "markhor-clipboa" in the
/// sweep). When comm looks truncated, recover the full
/// name from the exe link / argv[0] basename when it
/// extends the comm prefix. Pure.
fn full_proc_name(comm: &str, exe_base: Option<&str>, argv0_base: Option<&str>) -> String {
    if comm.chars().count() >= 15 {
        for cand in [exe_base, argv0_base].into_iter().flatten() {
            let cand = cand.trim();
            if cand.len() > comm.len() && cand.starts_with(comm) {
                return cand.to_string();
            }
        }
    }
    comm.to_string()
}

/// Page size in KiB from /proc/self/auxv AT_PAGESZ
/// (6), cached. Hardcoded 4 KiB under-reported memory
/// 4x on 16 KiB-page arm64 kernels.
fn page_kb() -> f64 {
    static KB: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    *KB.get_or_init(|| {
        if let Ok(auxv) = std::fs::read("/proc/self/auxv") {
            for pair in auxv.chunks_exact(16) {
                let key = u64::from_ne_bytes(pair[..8].try_into().unwrap());
                let val = u64::from_ne_bytes(pair[8..].try_into().unwrap());
                if key == 6 && val >= 1024 {
                    return val as f64 / 1024.0;
                }
            }
        }
        4.0
    })
}

fn read_procs(prev: &HashMap<(i32, u64), u64>, elapsed_s: f64) -> Vec<Proc> {
    let page_kb = page_kb();
    let mut users: HashMap<u32, String> = HashMap::new();
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir("/proc") else {
        return out;
    };
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Ok(pid) = name.parse::<i32>() else { continue };
        let base = entry.path();
        let Ok(stat) = std::fs::read_to_string(base.join("stat")) else {
            continue;
        };
        // comm may contain spaces/parens: split at last ')'.
        let Some(close) = stat.rfind(')') else { continue };
        let comm = stat[stat.find('(').unwrap_or(0) + 1..close].to_string();
        let rest: Vec<&str> = stat[close + 2..].split_whitespace().collect();
        if rest.len() < 22 {
            continue;
        }
        let state = match rest[0] {
            "R" => "Running",
            "S" => "Sleeping",
            "D" => "Disk wait",
            "Z" => "Zombie",
            "T" => "Stopped",
            _ => rest[0],
        }
        .to_string();
        let utime: u64 = rest[11].parse().unwrap_or(0);
        let stime: u64 = rest[12].parse().unwrap_or(0);
        let ticks = utime + stime;
        let rss_pages: f64 = rest[21].parse().unwrap_or(0.0);
        let start: u64 = rest[19].parse().unwrap_or(0);
        let cpu = match prev.get(&(pid, start)) {
            Some(&old) if elapsed_s > 0.0 => {
                // 100 ticks/s (USER_HZ on Linux x86/arm).
                ((ticks.saturating_sub(old)) as f64 / 100.0) / elapsed_s * 100.0
            }
            _ => 0.0,
        };
        let uid = std::fs::read_to_string(base.join("status"))
            .ok()
            .and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with("Uid:"))
                    .and_then(|l| l.split_whitespace().nth(1))
                    .and_then(|v| v.parse::<u32>().ok())
            })
            .unwrap_or(0);
        let user = users.entry(uid).or_insert_with(|| user_name(uid)).clone();
        let name = if comm.chars().count() >= 15 {
            let exe = std::fs::read_link(base.join("exe")).ok()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()));
            let argv0 = std::fs::read(base.join("cmdline")).ok()
                .and_then(|b| b.split(|&c| c == 0).next().map(|a| {
                    String::from_utf8_lossy(a).rsplit('/').next().unwrap_or("").to_string()
                }));
            full_proc_name(&comm, exe.as_deref(), argv0.as_deref())
        } else {
            comm
        };
        out.push(Proc {
            pid,
            name,
            user,
            cpu,
            mem_mb: rss_pages * page_kb / 1024.0,
            state,
            ticks,
            start,
        });
    }
    out
}

fn system_totals() -> (f64, f64, f64) {
    // (mem used GB, mem total GB, load1)
    let mut total = 0.0;
    let mut avail = 0.0;
    if let Ok(info) = std::fs::read_to_string("/proc/meminfo") {
        for line in info.lines() {
            if let Some(v) = line.strip_prefix("MemTotal:") {
                total = v.split_whitespace().next().and_then(|n| n.parse::<f64>().ok()).unwrap_or(0.0);
            }
            if let Some(v) = line.strip_prefix("MemAvailable:") {
                avail = v.split_whitespace().next().and_then(|n| n.parse::<f64>().ok()).unwrap_or(0.0);
            }
        }
    }
    let load = std::fs::read_to_string("/proc/loadavg")
        .ok()
        .and_then(|s| s.split_whitespace().next().and_then(|n| n.parse::<f64>().ok()))
        .unwrap_or(0.0);
    ((total - avail) / 1048576.0, total / 1048576.0, load)
}

#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Cpu,
    Mem,
    Name,
    Pid,
}

struct App {
    conn: markhor_x11::Conn,
    win: u32,
    w: i32,
    h: i32,
    theme: LiveTheme,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    procs: Vec<Proc>,
    prev_ticks: HashMap<(i32, u64), u64>,
    last_sample: std::time::Instant,
    sort: Sort,
    search: String,
    search_c: usize,
    search_focus: bool,
    selected: Option<i32>,
    scroll: usize,
    confirm_kill: Option<(i32, u64)>,
    status: String,
    uptime: String, // R294
    dirty: bool,
}

impl App {
    fn sample(&mut self) {
        let elapsed = self.last_sample.elapsed().as_secs_f64();
        self.procs = read_procs(&self.prev_ticks, elapsed.max(0.1));
        self.prev_ticks = self.procs.iter().map(|p| ((p.pid, p.start), p.ticks)).collect();
        self.last_sample = std::time::Instant::now();
        // R294: shared uptime spelling in the status line.
        let secs = std::fs::read_to_string("/proc/uptime").ok()
            .and_then(|s| s.split_whitespace().next().and_then(|n| n.parse::<f64>().ok()))
            .map(|f| f as u64).unwrap_or(0);
        self.uptime = markhor_core::names::fmt_uptime(secs);
        self.dirty = true;
    }

    fn visible(&self) -> Vec<Proc> {
        let q = self.search.to_lowercase();
        let mut v: Vec<Proc> = self
            .procs
            .iter()
            .filter(|p| {
                q.is_empty()
                    || p.name.to_lowercase().contains(&q)
                    || p.user.to_lowercase().contains(&q)
                    || p.pid.to_string() == q
            })
            .cloned()
            .collect();
        match self.sort {
            Sort::Cpu => v.sort_by(|a, b| b.cpu.partial_cmp(&a.cpu).unwrap()),
            Sort::Mem => v.sort_by(|a, b| b.mem_mb.partial_cmp(&a.mem_mb).unwrap()),
            Sort::Name => v.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
            Sort::Pid => v.sort_by_key(|p| p.pid),
        }
        v
    }

    fn act(&mut self, action: &str) {
        match action {
            "sort:cpu" => self.sort = Sort::Cpu,
            "sort:mem" => self.sort = Sort::Mem,
            "sort:name" => self.sort = Sort::Name,
            "sort:pid" => self.sort = Sort::Pid,
            "field:search" => self.search_focus = true,
            "search:clear" => { self.search.clear(); self.search_c = 0; self.search_focus = true; }
            "kill" => {
                if let Some(pid) = self.selected {
                    // R162: identity is (pid, starttime). If
                    // the selected process exited and its pid
                    // was reused, confirm must not kill the
                    // new owner of the pid.
                    let cur = self.procs.iter().find(|p| p.pid == pid)
                        .map(|p| (p.pid, p.start));
                    if cur.is_none() {
                        self.status = format!("Process {} already exited", pid);
                        self.confirm_kill = None;
                    } else if self.confirm_kill == cur {
                        // SIGTERM via kill(1); own processes
                        // only — the kernel enforces it and
                        // we report the result honestly.
                        let ok = std::process::Command::new("kill")
                            .arg(pid.to_string())
                            .status()
                            .map(|s| s.success())
                            .unwrap_or(false);
                        self.status = if ok {
                            format!("Sent Quit to process {}", pid)
                        } else {
                            format!("Could not quit process {} (not yours?)", pid)
                        };
                        println!("ACTIVITY_KILL pid={} ok={}", pid, ok);
                        self.confirm_kill = None;
                        self.sample();
                    } else {
                        self.confirm_kill = cur;
                        let name = self
                            .procs
                            .iter()
                            .find(|p| p.pid == pid)
                            .map(|p| p.name.clone())
                            .unwrap_or_default();
                        self.status =
                            format!("Click Quit Process again to quit {} ({})", name, pid);
                    }
                }
            }
            a if a.starts_with("proc:") => {
                if let Ok(pid) = a[5..].parse::<i32>() {
                    self.selected = Some(pid);
                    self.confirm_kill = None;
                    self.search_focus = false;
                }
            }
            _ => {}
        }
        self.dirty = true;
    }

    fn draw(&mut self) {
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (w, h) = (self.w.max(50), self.h.max(50));
        let surf = markhor_render::new_surface(w, h);
        let ctx = cairo::Context::new(&surf).unwrap();
        self.hits.clear();
        markhor_render::set(&ctx, t.colors.c(&t.colors.background));
        ctx.rectangle(0.0, 0.0, w as f64, h as f64);
        let _ = ctx.fill();
        let pad = m.spacing_lg;
        markhor_appkit::heading_box(&ctx, pad, 14, 200, &m, &t, "Activity");
        let (used, total, load) = system_totals();
        markhor_render::draw_text_box(
            &ctx,
            (pad + 130) as f64,
            20.0,
            420.0,
            &m.font_family,
            m.small_font_size,
            markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary),
            &format!(
                "Memory {:.1} of {:.1} GB  ·  Load {:.2}  ·  {} processes",
                used,
                total,
                load,
                self.procs.len()
            ),
            false,
        );
        // Toolbar: sort group + search + quit.
        let mut bx = w - pad;
        macro_rules! toolbar {
            ($label:expr, $action:expr, $active:expr, $disabled:expr) => {{
                let bw = markhor_appkit::button_width(&ctx, $label, &m);
                bx -= bw;
                let state = markhor_appkit::ControlState {
                    disabled: $disabled,
                    ..Default::default()
                };
                markhor_appkit::button_state(
                    &ctx,
                    &mut self.hits,
                    bx,
                    12,
                    bw,
                    $label,
                    $active,
                    $action,
                    state,
                    &m,
                    &t,
                );
                bx -= m.spacing_sm;
            }};
        }
        toolbar!(
            "Quit Process",
            "kill",
            self.confirm_kill.is_some(),
            self.selected.is_none()
        );
        bx -= m.spacing_md;
        toolbar!("PID", "sort:pid", self.sort == Sort::Pid, false);
        toolbar!("Name", "sort:name", self.sort == Sort::Name, false);
        toolbar!("Memory", "sort:mem", self.sort == Sort::Mem, false);
        toolbar!("% CPU", "sort:cpu", self.sort == Sort::Cpu, false);

        let top = 56;
        markhor_appkit::search_field(
            &ctx,
            &mut self.hits,
            pad,
            top,
            280,
            &self.search,
            self.search_c,
            self.search_focus,
            "Search processes",
            "field:search",
            Some("search:clear"),
            &m,
            &t,
        );
        // Table header.
        let table_top = top + m.field_height + m.spacing_md;
        let cols: [(&str, i32); 6] = [
            ("Process Name", pad + 10),
            ("% CPU", w - pad - 420),
            ("Memory", w - pad - 330),
            ("PID", w - pad - 230),
            ("User", w - pad - 160),
            ("State", w - pad - 80),
        ];
        for (label, x) in cols {
            let sorted = match label {
                "Process Name" if self.sort == Sort::Name => Some(true),
                "% CPU" if self.sort == Sort::Cpu => Some(false),
                "Memory" if self.sort == Sort::Mem => Some(false),
                "PID" if self.sort == Sort::Pid => Some(true),
                _ => None,
            };
            markhor_appkit::draw_column_header(&ctx, x as f64,
                (table_top - 2) as f64, 120.0, label, sorted, &m, &t);
        }
        markhor_appkit::draw_separator_inset(&ctx, 0.0,
            (table_top + 20) as f64, w as f64, pad as f64, &t); // R289

        let visible = self.visible();
        let row_h = 26;
        let list_top = table_top + 24;
        let rows = ((h - list_top - 36) / row_h).max(1) as usize;
        self.scroll = self.scroll.min(visible.len().saturating_sub(1));
        for (vi, p) in visible.iter().skip(self.scroll).take(rows).enumerate() {
            let y = list_top + vi as i32 * row_h;
            // R288: zebra rows like macOS Activity Monitor;
            // selection wash below paints over it.
            if let Some(z) = markhor_appkit::table_row_fill(false, vi % 2 == 1, &t) {
                markhor_render::fill_rounded(&ctx, pad as f64, y as f64,
                    (w - pad * 2) as f64, (row_h - 2) as f64, m.selection_radius, z);
            }
            if self.selected == Some(p.pid) {
                let (fill, _) = t.colors.accent_pair();
                markhor_render::fill_rounded(
                    &ctx,
                    pad as f64,
                    y as f64,
                    (w - pad * 2) as f64,
                    (row_h - 2) as f64,
                    m.selection_radius,
                    fill.with_alpha(0.25),
                );
            }
            let cells: [(String, i32); 6] = [
                (p.name.clone(), cols[0].1),
                (format!("{:.1}", p.cpu), cols[1].1),
                (format!("{:.0} MB", p.mem_mb), cols[2].1),
                (p.pid.to_string(), cols[3].1),
                (p.user.clone(), cols[4].1),
                (p.state.clone(), cols[5].1),
            ];
            for (text, x) in cells {
                markhor_render::draw_text_box_vcenter(
                    &ctx,
                    x as f64,
                    y as f64,
                    130.0,
                    row_h as f64,
                    &m.font_family,
                    m.font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text),
                    &text,
                    false,
                );
            }
            self.hits
                .push(pad, y, w - pad * 2, row_h - 2, &format!("proc:{}", p.pid));
        }
        // R123: Tab focus ring (keyboard traversal below).
        markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
        let status_default = format!("Up {} · Sorted by % CPU. Select a process to quit it.", self.uptime);
        markhor_appkit::draw_status_line(&ctx, pad as f64,
            (h - markhor_appkit::STATUS_LINE_BOTTOM) as f64,
            (w - pad * 2) as f64,
            if self.status.is_empty() { &status_default } else { &self.status }, &m, &t);
        drop(ctx);
        let mut surf = surf;
        markhor_render::present(&self.conn, self.win, &mut surf, 0, 0);
        self.dirty = false;
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("Usage: markhor-activity");
        return;
    }
    let (conn, win, w, h) = markhor_appkit::open_window_sized(
        "markhor-activity",
        "Activity",
        "MARKHOR_ACTIVITY_GEOMETRY",
        (190, 90, 900, 600),
        markhor_appkit::WindowSize { min: (640, 400), max: None },
    );
    let mut app = App {
        conn,
        win,
        w,
        h,
        theme: LiveTheme::new(),
        hits: Hits::default(),
        tracker: markhor_appkit::HoverTracker::new(),
        procs: Vec::new(),
        prev_ticks: HashMap::new(),
        last_sample: std::time::Instant::now(),
        sort: Sort::Cpu,
        search: String::new(),
        search_c: 0,
        search_focus: false,
        selected: None,
        scroll: 0,
        confirm_kill: None,
        status: String::new(),
        uptime: String::new(),
        dirty: true,
    };
    app.sample();
    let menubar: markhor_appkit::appmenu::Menus = vec![
        (
            "View".into(),
            vec![
                ("Sort by % CPU".into(), "sort:cpu".into()),
                ("Sort by Memory".into(), "sort:mem".into()),
                ("Sort by Name".into(), "sort:name".into()),
            ],
        ),
        (
            "Process".into(),
            vec![("Quit Process".into(), "kill".into())],
        ),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    println!("ACTIVITY_READY procs={}", app.procs.len());
    markhor_core::log("markhor-activity", "ACTIVITY_READY");
    app.draw();
    loop {
        if app.theme.poll() {
            app.dirty = true;
        }
        if app.last_sample.elapsed() >= std::time::Duration::from_secs(1) {
            app.sample();
        }
        if let Some(event) = markhor_appkit::poll_event(&app.conn) {
            if let Some(action) =
                markhor_appkit::appmenu::action_for(&app.conn, &menubar, &event)
            {
                app.act(&action);
            }
            match event {
                Event::Expose(e) => {
                    if e.window == app.win && e.count == 0 {
                        app.dirty = true;
                    }
                }
                Event::ConfigureNotify(e) => {
                    if e.window == app.win
                        && (app.w != e.width as i32 || app.h != e.height as i32)
                    {
                        app.w = e.width as i32;
                        app.h = e.height as i32;
                        app.dirty = true;
                    }
                }
                Event::MotionNotify(e) => {
                    app.tracker.pointer =
                        Some((e.event_x as i32, e.event_y as i32));
                    app.tracker
                        .apply_cursor(&app.conn, app.win, &app.hits, &app.theme.theme);
                }
                Event::ButtonPress(e) => {
                    if e.detail == 4 || e.detail == 5 {
                        if e.detail == 4 {
                            app.scroll = app.scroll.saturating_sub(3);
                        } else {
                            app.scroll += 3;
                        }
                        app.dirty = true;
                    } else if e.detail == 1 {
                        if let Some(action) =
                            app.hits.at(e.event_x as i32, e.event_y as i32)
                        {
                            app.act(&action);
                        }
                    }
                }
                Event::KeyPress(e) => {
                    // R123: keyboard drive — Tab/Shift-Tab over
                    // toolbar+search, Enter/Space activates,
                    // Up/Down moves process selection (scroll
                    // follows), Escape blurs search. Before:
                    // search focus was mouse-only and no
                    // control was keyboard-reachable at all.
                    if let Some(fk) = app.tracker.focus_key(&app.hits, e.detail, u16::from(e.state)) {
                        match fk {
                            markhor_appkit::FocusKey::Moved(a, kind) => {
                                app.search_focus = kind == markhor_appkit::HitKind::TextField;
                                println!("ACTIVITY_FOCUS {}", a);
                            }
                            markhor_appkit::FocusKey::Activate(a) => app.act(&a),
                        }
                        app.dirty = true;
                    } else if let Some(key) =
                        markhor_appkit::decode_key(e.detail, u16::from(e.state))
                    {
                        match key {
                            Key::Down | Key::Up => {
                                let vis = app.visible();
                                if !vis.is_empty() {
                                    let cur = app.selected
                                        .and_then(|pid| vis.iter().position(|p| p.pid == pid));
                                    let idx = match (cur, key) {
                                        (None, _) => 0,
                                        (Some(i), Key::Down) => (i + 1).min(vis.len() - 1),
                                        (Some(i), _) => i.saturating_sub(1),
                                    };
                                    app.selected = Some(vis[idx].pid);
                                    app.confirm_kill = None;
                                    if idx < app.scroll { app.scroll = idx; }
                                    if idx >= app.scroll + 12 { app.scroll = idx - 11; }
                                }
                                app.dirty = true;
                            }
                            Key::Escape => {
                                app.search_focus = false;
                                app.dirty = true;
                            }
                            _ if app.search_focus => {
                                markhor_appkit::edit_line(
                                    &mut app.search,
                                    &mut app.search_c,
                                    &key,
                                );
                                app.scroll = 0;
                                app.dirty = true;
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        if app.dirty {
            app.draw();
        }
        let _ = app.conn.flush();
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncated_comm_recovers_full_name() {
        assert_eq!(full_proc_name("markhor-activit", Some("markhor-activity"), None),
                   "markhor-activity");
        assert_eq!(full_proc_name("markhor-clipboa", None, Some("markhor-clipboard")),
                   "markhor-clipboard");
        assert_eq!(full_proc_name("Xvfb", Some("Xvfb"), None), "Xvfb");
        assert_eq!(full_proc_name("systemd-journal", Some("systemd-journald"), None),
                   "systemd-journald");
        assert_eq!(full_proc_name("markhor-activit", Some("other"), None),
                   "markhor-activit");
    }

    #[test]
    fn reads_real_procs() {
        let procs = read_procs(&HashMap::new(), 1.0);
        assert!(!procs.is_empty());
        assert!(procs.iter().any(|p| p.pid == std::process::id() as i32));
        assert!(procs.iter().all(|p| p.start > 0));
        assert!(page_kb() >= 4.0);
        let (used, total, _load) = system_totals();
        assert!(total > 0.0 && used >= 0.0 && used <= total);
    }
}
