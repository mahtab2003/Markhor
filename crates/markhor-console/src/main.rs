// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-console — Console (macOS Console equivalent).
//!
//! Live system log from journalctl (JSON, priority-aware),
//! /var/log files tailed in place, and per-process streams
//! (journalctl _PID=). Search, level filter, pause, copy,
//! export. Unreadable logs are shown locked, not hidden.

mod core;

use std::io::BufRead;
use std::sync::mpsc::{channel, Receiver, Sender};

use x11rb::connection::Connection as _;
use x11rb::protocol::Event;

use core::{Level, LogLine};
use markhor_appkit::{Hits, Key};
use markhor_theme::LiveTheme;

#[derive(Clone, PartialEq)]
enum Source {
    Journal,
    File(std::path::PathBuf),
    Process(i32, String),
}

impl Source {
    fn title(&self) -> String {
        match self {
            Source::Journal => "System Log".into(),
            Source::File(p) => p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| p.display().to_string()),
            Source::Process(pid, comm) => format!("{} ({})", comm, pid),
        }
    }
}

enum Msg {
    Line(u64, LogLine), // generation, line
    StreamEnded(u64, String),
}

struct App {
    conn: markhor_x11::Conn,
    win: u32,
    w: i32,
    h: i32,
    theme: LiveTheme,
    icons: markhor_render::IconCache,
    glyphs: markhor_render::GlyphCache,
    clip: markhor_appkit::Clipboard,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    source: Source,
    log_files: Vec<(std::path::PathBuf, bool)>,
    lines: Vec<LogLine>,
    paused: bool,
    pending: usize,
    search: String,
    search_c: usize,
    search_focus: bool,
    min_level: Level,
    selected: Option<usize>, // index into filtered view
    scroll: usize,           // rows from top of filtered view
    follow: bool,
    status: String,
    child: Option<std::process::Child>,
    generation: u64,
    file_offset: u64,
    last_poll: std::time::Instant,
    panel: Option<markhor_appkit::OpenPanel>,
    proc_picker: bool,
    proc_search: String,
    proc_search_c: usize,
    processes: Vec<(i32, String)>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    demo: bool,
    dirty: bool,
}

fn tz_offset_secs() -> i64 {
    // Local wall time minus UTC, from appkit's clock.
    let local_min = markhor_appkit::to_epoch_min(&markhor_appkit::now_local());
    let utc_min = markhor_appkit::now_unix() / 60;
    (local_min - utc_min) * 60
}

fn demo_lines() -> Vec<LogLine> {
    let rows = [
        ("18:31:02", Level::Info, "systemd", "Started Markhor Desktop Session."),
        ("18:31:03", Level::Info, "NetworkManager", "wlan0: connected to HomeNet, signal 82%"),
        ("18:31:05", Level::Info, "markhor-panel", "Panel ready on output eDP-1 (1920x1080)"),
        ("18:31:07", Level::Warn, "bluetoothd", "Failed to set mode: Blocked through rfkill (0x12)"),
        ("18:31:09", Level::Info, "pipewire", "Audio device HDA Intel PCH opened, 48000 Hz"),
        ("18:31:12", Level::Debug, "markhor-dock", "Magnification spring settled in 3 frames"),
        ("18:31:15", Level::Info, "sshd", "Accepted publickey for demo from 192.168.1.20"),
        ("18:31:21", Level::Error, "kernel", "EXT4-fs (sda1): mounted filesystem with ordered data mode"),
        ("18:31:24", Level::Warn, "systemd", "markhor-store.service: watchdog timeout, restarting"),
        ("18:31:26", Level::Info, "systemd", "markhor-store.service: scheduled restart, counter is at 1"),
        ("18:31:30", Level::Info, "cron", "(demo) CMD (run-parts /etc/cron.hourly)"),
        ("18:31:33", Level::Info, "markhor-notify", "Notification delivered: Backup finished"),
        ("18:31:40", Level::Debug, "dbus-daemon", "Activating service name='org.freedesktop.portal.Desktop'"),
        ("18:31:44", Level::Info, "udisksd", "Mounted /dev/sdb1 at /run/media/demo/BACKUP"),
        ("18:31:47", Level::Error, "smartd", "Device: /dev/sda, 2 Currently unreadable sectors"),
        ("18:31:52", Level::Info, "systemd", "Reached target Graphical Interface."),
        ("18:31:53", Level::Error, "systemd-coredump", "Process 4242 (wmctrl) of user 1000 dumped core. Stack trace of thread 4242: #0 0x7f2c libc.so.6 #1 0x55aa wmctrl #2 0x7f2c __libc_start_main"),
        ("18:31:54", Level::Error, "systemd-coredump", "Process 4243 (wmctrl) of user 1000 dumped core. Stack trace of thread 4243: #0 0x7f2c libc.so.6 #1 0x55aa wmctrl #2 0x7f2c __libc_start_main"),
        ("18:31:55", Level::Warn, "kernel", "usb 1-2: device descriptor read/64, error -71 (repeated 12 times in the last minute, giving up on this port until replug)"),
    ];
    rows.iter()
        .map(|(t, l, s, m)| LogLine {
            time: t.to_string(),
            level: *l,
            source: s.to_string(),
            message: m.to_string(),
            raw: m.to_string(),
            repeat: 1,
        })
        .collect()
}

impl App {
    fn stop_stream(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn open_source(&mut self, source: Source) {
        self.stop_stream();
        self.generation += 1;
        self.source = source;
        self.lines.clear();
        self.selected = None;
        self.scroll = 0;
        self.follow = true;
        self.pending = 0;
        if self.demo {
            for line in demo_lines() {
                self.push_line(line);
            }
            self.status = format!("{} · demo data", self.source.title());
            self.dirty = true;
            return;
        }
        match &self.source {
            Source::Journal | Source::Process(_, _) => {
                let mut args = vec![
                    "-o".to_string(),
                    "json".into(),
                    "--no-pager".into(),
                    "-n".into(),
                    "400".into(),
                    "-f".into(),
                ];
                if let Source::Process(pid, _) = &self.source {
                    args.push(format!("_PID={}", pid));
                }
                match std::process::Command::new("journalctl")
                    .args(&args)
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped())
                    .spawn()
                {
                    Ok(mut child) => {
                        let gen = self.generation;
                        let tx = self.tx.clone();
                        if let Some(stdout) = child.stdout.take() {
                            std::thread::spawn(move || {
                                let offset = tz_offset_secs();
                                let reader = std::io::BufReader::new(stdout);
                                for line in reader.lines() {
                                    match line {
                                        Ok(l) => {
                                            if let Some(parsed) = core::parse_journal_json(&l, offset) {
                                                if tx.send(Msg::Line(gen, parsed)).is_err() {
                                                    break;
                                                }
                                            }
                                        }
                                        Err(_) => break,
                                    }
                                }
                                let _ = tx.send(Msg::StreamEnded(gen, "journal stream ended".into()));
                            });
                        }
                        self.child = Some(child);
                        self.status = format!("{} · live", self.source.title());
                    }
                    Err(e) => {
                        self.status = format!("Cannot run journalctl: {}", e);
                    }
                }
            }
            Source::File(path) => {
                let fallback = self.source.title();
                match core::tail_file(path, 800, 2 << 20) {
                    Ok(raw) => {
                        self.lines = raw.iter().map(|l| core::parse_plain_line(l, &fallback)).collect();
                        self.file_offset = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                        self.status = format!("{} · {} lines · live tail", fallback, self.lines.len());
                    }
                    Err(e) => {
                        self.status = format!("{} (administrator rights may be needed)", e);
                    }
                }
            }
        }
        self.dirty = true;
    }

    fn filtered(&self) -> Vec<&LogLine> {
        self.lines
            .iter()
            .filter(|l| core::matches(l, &self.search, self.min_level))
            .collect()
    }

    fn push_line(&mut self, line: LogLine) {
        if self.paused {
            self.pending += 1;
        }
        // r300fix5: collapse a consecutive identical flood
        // (crash loop every second) into one row, ×N badge.
        // Time differs per occurrence; identity is
        // source+level+message with digits normalised so
        // "Process 4242 …" / "Process 4243 …" also collapse.
        let key = |l: &LogLine| {
            let norm: String = l.message.chars().map(|c| if c.is_ascii_digit() { '#' } else { c }).collect();
            (l.source.clone(), l.level, norm)
        };
        if let Some(last) = self.lines.last_mut() {
            if key(last) == key(&line) {
                last.repeat += 1;
                last.time = line.time;
                self.dirty = true;
                return;
            }
        }
        self.lines.push(line);
        if self.lines.len() > 6000 {
            self.lines.drain(..1000);
        }
        self.dirty = true;
    }

    fn act(&mut self, action: &str) {
        if self.proc_picker {
            match action {
                "proc:cancel" => self.proc_picker = false,
                "proc:field" => {}
                a if a.starts_with("proc:pick:") => {
                    if let Ok(pid) = a[10..].parse::<i32>() {
                        let comm = self
                            .processes
                            .iter()
                            .find(|(p, _)| *p == pid)
                            .map(|(_, c)| c.clone())
                            .unwrap_or_default();
                        self.proc_picker = false;
                        self.open_source(Source::Process(pid, comm));
                    }
                }
                _ => {}
            }
            self.dirty = true;
            return;
        }
        match action {
            "pause" => {
                self.paused = !self.paused;
                if !self.paused {
                    self.pending = 0;
                    self.follow = true;
                }
                self.status = if self.paused {
                    "Paused — new messages are held".into()
                } else {
                    format!("{} · live", self.source.title())
                };
            }
            "clear" => {
                self.lines.clear();
                self.selected = None;
                self.scroll = 0;
                self.pending = 0;
                self.status = "Cleared (the log itself is untouched)".into();
            }
            "copy" => {
                let filtered = self.filtered();
                let text = match self.selected.and_then(|i| filtered.get(i)) {
                    Some(l) => core::export_text(&[(*l).clone()]),
                    None => core::export_text(&filtered.iter().map(|l| (*l).clone()).collect::<Vec<_>>()),
                };
                let n = text.lines().count();
                self.clip.set_text(&self.conn, text.trim_end());
                self.status = format!("Copied {} line{}", n, if n == 1 { "" } else { "s" });
            }
            "export" => {
                let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
                let mut spec = markhor_appkit::PanelSpec::open_file(
                    "Export Log",
                    std::path::PathBuf::from(home),
                );
                spec.kind = markhor_appkit::PanelKind::SaveFile;
                spec.choose_label = "Export".into();
                spec.save_name = "console-export.log".into();
                self.panel = Some(markhor_appkit::OpenPanel::new(spec));
            }
            "process" => {
                self.processes = if self.demo {
                    vec![
                        (1204, "markhor-panel".into()),
                        (1211, "markhor-dock".into()),
                        (987, "systemd".into()),
                        (2048, "firefox".into()),
                    ]
                } else {
                    core::list_processes()
                };
                self.proc_search.clear();
                self.proc_search_c = 0;
                self.proc_picker = true;
            }
            "refresh" => {
                if !self.demo {
                    self.log_files = core::list_log_files(std::path::Path::new("/var/log"));
                }
                let src = self.source.clone();
                self.open_source(src);
            }
            "field:search" => self.search_focus = true,
            "search:clear" => {
                self.search.clear();
                self.search_c = 0;
                self.search_focus = true;
            }
            "level:all" => self.min_level = Level::Debug,
            "level:info" => self.min_level = Level::Info,
            "level:warn" => self.min_level = Level::Warn,
            "level:error" => self.min_level = Level::Error,
            "src:journal" => self.open_source(Source::Journal),
            a if a.starts_with("src:file:") => {
                if let Ok(i) = a[9..].parse::<usize>() {
                    if let Some((path, readable)) = self.log_files.get(i).cloned() {
                        if readable || self.demo {
                            self.open_source(Source::File(path));
                        } else {
                            self.status = format!(
                                "{} is not readable by your user (administrator rights needed)",
                                path.display()
                            );
                        }
                    }
                }
            }
            a if a.starts_with("line:") => {
                if let Ok(i) = a[5..].parse::<usize>() {
                    self.selected = Some(i);
                    self.search_focus = false;
                }
            }
            _ => {}
        }
        self.dirty = true;
    }

    fn panel_outcome(&mut self, outcome: Option<markhor_appkit::PanelOutcome>) {
        match outcome {
            Some(markhor_appkit::PanelOutcome::Chosen(path)) => {
                self.panel = None;
                let filtered: Vec<LogLine> = self.filtered().iter().map(|l| (*l).clone()).collect();
                match std::fs::write(&path, core::export_text(&filtered)) {
                    Ok(()) => {
                        self.status = format!(
                            "Exported {} lines to {}",
                            filtered.len(),
                            path.display()
                        )
                    }
                    Err(e) => self.status = format!("Export failed: {}", e),
                }
            }
            Some(markhor_appkit::PanelOutcome::Cancelled) => self.panel = None,
            None => {}
        }
        self.dirty = true;
    }

    fn poll(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Line(gen, line) => {
                    if gen == self.generation {
                        self.push_line(line);
                    }
                }
                Msg::StreamEnded(gen, why) => {
                    if gen == self.generation && !self.demo {
                        self.status = format!("{} · {}", self.source.title(), why);
                        self.dirty = true;
                    }
                }
            }
        }
        if !self.demo && self.last_poll.elapsed() >= std::time::Duration::from_millis(500) {
            self.last_poll = std::time::Instant::now();
            if let Source::File(path) = self.source.clone() {
                let fallback = self.source.title();
                for raw in core::poll_file(&path, &mut self.file_offset) {
                    let line = core::parse_plain_line(&raw, &fallback);
                    self.push_line(line);
                }
            }
        }
    }
}

fn text(
    ctx: &cairo::Context,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    m: &markhor_theme::Metrics,
    size: f64,
    weight: markhor_render::Weight,
    color: markhor_theme::Rgba,
    s: &str,
) {
    markhor_render::draw_text_box_vcenter(ctx, x, y, w.max(0.0), h, &m.font_family, size, weight, color, s, false);
}

impl App {
    #[allow(clippy::too_many_arguments)]
    fn toolbar_item(
        &mut self,
        ctx: &cairo::Context,
        x: i32,
        icon: &str,
        label: &str,
        action: &str,
        enabled: bool,
        m: &markhor_theme::Metrics,
        t: &markhor_theme::Theme,
    ) {
        let (w, h, y) = (62, 52, 6);
        let hovered = self
            .tracker
            .pointer
            .map(|(px, py)| px >= x && px < x + w && py >= y && py < y + h)
            .unwrap_or(false);
        if enabled && hovered {
            markhor_render::fill_rounded(ctx, x as f64 + 2.0, y as f64, (w - 4) as f64, h as f64, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(0.35));
        }
        let ink = t.colors.c(&t.colors.text).with_alpha(if enabled { 1.0 } else { 0.35 });
        if icon.starts_with("lucide:") {
            self.glyphs.draw(ctx, icon, x as f64 + (w - 24) as f64 / 2.0, y as f64 + 4.0, 24.0, ink);
        } else {
            self.icons.draw_icon(ctx, icon, label, x as f64 + (w - 26) as f64 / 2.0, y as f64 + 3.0, 26.0);
        }
        markhor_render::draw_text_box_vcenter(ctx, x as f64, (y + 30) as f64, w as f64, 18.0, &m.font_family, m.small_font_size - 1.0, markhor_render::Weight::Normal, ink, label, true);
        if enabled {
            self.hits.push(x, y, w, h, action);
        } else {
            self.hits.push_disabled(x, y, w, h, action);
        }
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
        let ink = t.colors.c(&t.colors.text);
        let sub_ink = t.colors.c(&t.colors.text_secondary);
        markhor_appkit::heading_box(&ctx, pad, 16, 200, &m, &t, "Console");
        let items: Vec<(&str, &str, &str, bool)> = vec![
            ("lucide:refresh-cw", "Refresh", "refresh", true),
            (
                if self.paused { "media-playback-start" } else { "media-playback-pause" },
                if self.paused { "Resume" } else { "Pause" },
                "pause",
                true,
            ),
            ("lucide:cpu", "Process", "process", true),
            ("document-save", "Export", "export", !self.lines.is_empty()),
            ("lucide:trash-2", "Clear", "clear", !self.lines.is_empty()),
        ];
        let mut tx = w - pad - items.len() as i32 * 62;
        for (icon, label, action, enabled) in &items {
            self.toolbar_item(&ctx, tx, icon, label, action, *enabled, &m, &t);
            tx += 62;
        }
        markhor_appkit::draw_hairline_h(&ctx, 0.0, 64.0, w as f64, &t);

        // Sidebar: sources.
        let side_w = 220.min(w / 3).max(170);
        let mut sy = 74;
        markhor_appkit::draw_section_header(&ctx, (pad - 4) as f64, (sy + 6) as f64, (side_w - pad) as f64, "Reports", &m, &t);
        sy += 26;
        let row_h = 36;
        let mut source_row = |app: &mut App, y: i32, icon: &str, label: &str, active: bool, action: &str, locked: bool| {
            if active {
                let _ = markhor_appkit::draw_sidebar_row_bubble(&ctx, side_w, y, row_h - 4, &m, &t);
            }
            app.icons.draw_icon(&ctx, icon, label, 14.0, (y + 4) as f64, 22.0);
            text(&ctx, 44.0, y as f64, (side_w - 70) as f64, (row_h - 4) as f64, &m, m.font_size,
                 if active { markhor_render::Weight::Semibold } else { markhor_render::Weight::Normal },
                 if locked { sub_ink } else { ink }, label);
            if locked {
                app.glyphs.draw(&ctx, "lucide:lock", (side_w - 24) as f64, (y + 7) as f64, 14.0, sub_ink);
            }
            app.hits.push(4, y, side_w - 8, row_h - 4, action);
        };
        source_row(self, sy, "utilities-terminal", "System Log", self.source == Source::Journal, "src:journal", false);
        sy += row_h;
        if let Source::Process(pid, comm) = self.source.clone() {
            source_row(self, sy, "lucide:cpu", &format!("{} ({})", comm, pid), true, "process", false);
            sy += row_h;
        }
        sy += 8;
        markhor_appkit::draw_section_header(&ctx, (pad - 4) as f64, (sy + 6) as f64, (side_w - pad) as f64, "Log Files", &m, &t);
        sy += 26;
        let max_rows = ((h - sy - 40) / row_h).max(0) as usize;
        let files = self.log_files.clone();
        for (i, (path, readable)) in files.iter().take(max_rows).enumerate() {
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let active = self.source == Source::File(path.clone());
            source_row(self, sy, "text-x-generic", &name, active, &format!("src:file:{}", i), !readable);
            sy += row_h;
        }
        if files.is_empty() {
            text(&ctx, 14.0, sy as f64, (side_w - 24) as f64, 20.0, &m, m.small_font_size, markhor_render::Weight::Normal, sub_ink, "No files in /var/log");
        }
        markhor_appkit::draw_hairline_v(&ctx, side_w as f64, 64.0, (h - 64) as f64, &t);

        // Main pane: search + level filter.
        let dx = side_w + pad;
        let dw = (w - dx - pad).max(160);
        let search_w = (dw - 330).clamp(140, 340);
        markhor_appkit::search_field(&ctx, &mut self.hits, dx, 76, search_w, &self.search, self.search_c, self.search_focus, "Search messages", "field:search", Some("search:clear"), &m, &t);
        let levels = [
            ("All", "level:all", Level::Debug),
            ("Info", "level:info", Level::Info),
            ("Warnings", "level:warn", Level::Warn),
            ("Errors", "level:error", Level::Error),
        ];
        let widths: Vec<i32> = vec![52, 58, 92, 70];
        let seg_x = dx + dw - widths.iter().sum::<i32>() - 6;
        let rects = markhor_appkit::draw_segmented(&ctx, seg_x, 76, m.field_height, &widths,
            &levels.iter().map(|l| l.0).collect::<Vec<_>>(),
            levels.iter().position(|l| l.2 == self.min_level).unwrap_or(0),
            m.small_font_size, None, &m, &t);
        for (rect, (_, action, _)) in rects.iter().zip(levels.iter()) {
            self.hits.push(rect.0, rect.1, rect.2, rect.3, action);
        }
        // Copy button under toolbar row, right of search.
        let copy_w = markhor_appkit::button_width(&ctx, "Copy", &m);
        if seg_x - (dx + search_w) > copy_w + 16 {
            markhor_appkit::button_state(&ctx, &mut self.hits, dx + search_w + 10, 76, copy_w, "Copy", false, "copy",
                markhor_appkit::ControlState { disabled: self.lines.is_empty(), ..Default::default() }, &m, &t);
        }

        // Log lines.
        let filtered: Vec<LogLine> = self.filtered().iter().map(|l| (*l).clone()).collect();
        let list_top = 76 + m.field_height + 12;
        let row_h = 24;
        let rows = ((h - list_top - 68) / row_h).max(1) as usize;
        if self.follow && !self.paused {
            self.scroll = filtered.len().saturating_sub(rows);
        }
        self.scroll = self.scroll.min(filtered.len().saturating_sub(1));
        if filtered.is_empty() {
            markhor_appkit::empty_state_w(&ctx, &mut self.icons, "utilities-terminal", "No Messages",
                if self.lines.is_empty() { "Waiting for log messages…" } else { "Nothing matches the current filter" },
                (dx + dw / 2) as f64, ((list_top + h) / 2) as f64, dw as f64, &m, &t);
        }
        for (vi, line) in filtered.iter().skip(self.scroll).take(rows).enumerate() {
            let idx = self.scroll + vi;
            let y = list_top + vi as i32 * row_h;
            if vi % 2 == 1 {
                if let Some(z) = markhor_appkit::table_row_fill(false, true, &t) {
                    markhor_render::fill_rounded(&ctx, dx as f64, y as f64, dw as f64, (row_h - 2) as f64, m.selection_radius, z);
                }
            }
            if self.selected == Some(idx) {
                let (fill, _) = t.colors.accent_pair();
                markhor_render::fill_rounded(&ctx, dx as f64, y as f64, dw as f64, (row_h - 2) as f64, m.selection_radius, fill.with_alpha(0.25));
            }
            let dot = match line.level {
                Level::Error => markhor_theme::Rgba::rgb("#ff3b30"),
                Level::Warn => markhor_theme::Rgba::rgb("#ff9f0a"),
                Level::Info => markhor_theme::Rgba::rgb("#30d158"),
                Level::Debug => sub_ink,
            };
            markhor_appkit::draw_dot(&ctx, (dx + 8) as f64, (y + row_h / 2 - 1) as f64, 3.5, dot);
            text(&ctx, (dx + 20) as f64, y as f64, 72.0, row_h as f64, &m, m.small_font_size, markhor_render::Weight::Normal, sub_ink, &line.time);
            text(&ctx, (dx + 96) as f64, y as f64, 130.0, row_h as f64, &m, m.small_font_size, markhor_render::Weight::Semibold, ink, &line.source);
            let msg_x = dx + 232;
            if dw > 260 {
                let shown = if line.repeat > 1 {
                    format!("(×{}) {}", line.repeat, line.message)
                } else {
                    line.message.clone()
                };
                text(&ctx, msg_x as f64, y as f64, (dx + dw - msg_x) as f64, row_h as f64, &m, m.small_font_size, markhor_render::Weight::Normal, ink, &shown);
            }
            self.hits.push(dx, y, dw, row_h - 2, &format!("line:{}", idx));
        }
        let count_text = format!(
            "{} of {} messages{}{}",
            filtered.len(),
            self.lines.len(),
            if self.paused { " · paused" } else { "" },
            if self.pending > 0 { format!(" · {} held", self.pending) } else { String::new() }
        );
        text(&ctx, dx as f64, (h - 52) as f64, dw as f64, 18.0, &m, m.small_font_size, markhor_render::Weight::Normal, sub_ink, &count_text);

        if self.proc_picker {
            self.draw_proc_picker(&ctx, w, h, &m, &t);
        }
        if let Some(panel) = &mut self.panel {
            panel.paint(&ctx, w, h, &m, &t);
        }
        markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
        markhor_appkit::draw_status_line(&ctx, pad as f64, (h - markhor_appkit::STATUS_LINE_BOTTOM) as f64, (w - pad * 2) as f64, &self.status, &m, &t);
        drop(ctx);
        let mut surf = surf;
        markhor_render::present(&self.conn, self.win, &mut surf, 0, 0);
        self.dirty = false;
    }

    fn draw_proc_picker(&mut self, ctx: &cairo::Context, w: i32, h: i32, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        markhor_render::paint_scrim(ctx, 0.0, 0.0, w as f64, h as f64);
        let cw = 440.min(w - 32);
        let ch = 460.min(h - 32);
        let cx = (w - cw) / 2;
        let cy = (h - ch) / 2;
        markhor_appkit::draw_card(ctx, cx as f64, cy as f64, cw as f64, ch as f64, m, t);
        let ink = t.colors.c(&t.colors.text);
        let sub = t.colors.c(&t.colors.text_secondary);
        let px = cx + 24;
        let pw = cw - 48;
        markhor_appkit::heading_box(ctx, px, cy + 20, pw, m, t, "Process Log Stream");
        text(ctx, px as f64, (cy + 50) as f64, pw as f64, 20.0, m, m.small_font_size, markhor_render::Weight::Normal, sub,
             "Show journal messages from one process");
        markhor_appkit::search_field(ctx, &mut self.hits, px, cy + 76, pw, &self.proc_search, self.proc_search_c, true, "Search processes", "proc:field", None, m, t);
        let q = self.proc_search.to_ascii_lowercase();
        let procs: Vec<(i32, String)> = self
            .processes
            .iter()
            .filter(|(pid, comm)| q.is_empty() || comm.to_ascii_lowercase().contains(&q) || pid.to_string() == q)
            .cloned()
            .collect();
        let row_h = 32;
        let top = cy + 76 + m.field_height + 12;
        let rows = ((cy + ch - 68 - top) / row_h).max(0) as usize; // 16px above Cancel
        for (i, (pid, comm)) in procs.iter().take(rows).enumerate() {
            let y = top + i as i32 * row_h;
            self.glyphs.draw(ctx, "lucide:cpu", px as f64, (y + 5) as f64, 18.0, sub);
            text(ctx, (px + 28) as f64, y as f64, (pw - 110) as f64, row_h as f64, m, m.font_size, markhor_render::Weight::Medium, ink, comm);
            text(ctx, (px + pw - 80) as f64, y as f64, 80.0, row_h as f64, m, m.small_font_size, markhor_render::Weight::Normal, sub, &pid.to_string());
            self.hits.push(px, y, pw, row_h - 2, &format!("proc:pick:{}", pid));
        }
        if procs.is_empty() {
            text(ctx, px as f64, top as f64, pw as f64, 24.0, m, m.font_size, markhor_render::Weight::Normal, sub, "No matching processes");
        }
        let cancel_w = markhor_appkit::button_width(ctx, "Cancel", m);
        markhor_appkit::button_state(ctx, &mut self.hits, px + pw - cancel_w, cy + ch - 52, cancel_w, "Cancel", false, "proc:cancel", Default::default(), m, t);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("Usage: markhor-console");
        return;
    }
    let demo = std::env::var("MARKHOR_CONSOLE_DEMO").is_ok();
    let (conn, win, w, h) = markhor_appkit::open_window_sized(
        "markhor-console",
        "Console",
        "MARKHOR_CONSOLE_GEOMETRY",
        (180, 80, 960, 640),
        markhor_appkit::WindowSize { min: (760, 480), max: None },
    );
    let (_menu, clip) = markhor_appkit::menu_and_clipboard(&conn);
    let (tx, rx) = channel();
    let theme = LiveTheme::new();
    let icons = markhor_render::IconCache::new(&theme.theme.icon_theme.clone());
    let mut app = App {
        conn,
        win,
        w,
        h,
        theme,
        icons,
        glyphs: markhor_render::GlyphCache::new(),
        clip,
        hits: Hits::default(),
        tracker: markhor_appkit::HoverTracker::new(),
        source: Source::Journal,
        log_files: if demo {
            vec![
                (std::path::PathBuf::from("/var/log/syslog"), true),
                (std::path::PathBuf::from("/var/log/auth.log"), true),
                (std::path::PathBuf::from("/var/log/kern.log"), false),
                (std::path::PathBuf::from("/var/log/dpkg.log"), true),
            ]
        } else {
            core::list_log_files(std::path::Path::new("/var/log"))
        },
        lines: Vec::new(),
        paused: false,
        pending: 0,
        search: String::new(),
        search_c: 0,
        search_focus: false,
        min_level: Level::Debug,
        selected: None,
        scroll: 0,
        follow: true,
        status: String::new(),
        child: None,
        generation: 0,
        file_offset: 0,
        last_poll: std::time::Instant::now(),
        panel: None,
        proc_picker: false,
        proc_search: String::new(),
        proc_search_c: 0,
        processes: Vec::new(),
        tx,
        rx,
        demo,
        dirty: true,
    };
    app.open_source(Source::Journal);
    let menubar: markhor_appkit::appmenu::Menus = vec![
        (
            "View".into(),
            vec![
                ("Refresh".into(), "refresh".into()),
                ("Pause".into(), "pause".into()),
                ("Clear".into(), "clear".into()),
            ],
        ),
        (
            "Log".into(),
            vec![
                ("Copy".into(), "copy".into()),
                ("Export…".into(), "export".into()),
                ("Process Log Stream…".into(), "process".into()),
            ],
        ),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    println!("CONSOLE_READY lines={}", app.lines.len());
    markhor_core::log("markhor-console", "CONSOLE_READY");
    app.draw();
    loop {
        if app.theme.poll() {
            app.dirty = true;
        }
        app.poll();
        if let Some(panel) = &mut app.panel {
            if panel.poll() {
                app.dirty = true;
            }
        }
        if let Some(event) = markhor_appkit::poll_event(&app.conn) {
            app.clip.handle_event(&app.conn, &event);
            if let Some(action) = markhor_appkit::appmenu::action_for(&app.conn, &menubar, &event) {
                app.act(&action);
            }
            match event {
                Event::Expose(e) => {
                    if e.window == app.win && e.count == 0 {
                        app.dirty = true;
                    }
                }
                Event::ConfigureNotify(e) => {
                    if e.window == app.win && (app.w != e.width as i32 || app.h != e.height as i32) {
                        app.w = e.width as i32;
                        app.h = e.height as i32;
                        app.dirty = true;
                    }
                }
                Event::MotionNotify(e) => {
                    app.tracker.pointer = Some((e.event_x as i32, e.event_y as i32));
                    app.tracker.apply_cursor(&app.conn, app.win, &app.hits, &app.theme.theme);
                    app.dirty = true;
                }
                Event::ButtonPress(e) => {
                    if app.panel.is_some() {
                        let m = app.theme.metrics.clone();
                        let (pw, ph) = (app.w, app.h);
                        let outcome = app.panel.as_mut().and_then(|p| {
                            p.press(e.event_x as i32, e.event_y as i32, e.detail, pw, ph, &m)
                        });
                        app.panel_outcome(outcome);
                        app.dirty = true;
                    } else if e.detail == 4 || e.detail == 5 {
                        app.follow = false;
                        if e.detail == 4 {
                            app.scroll = app.scroll.saturating_sub(3);
                        } else {
                            app.scroll += 3;
                        }
                        app.dirty = true;
                    } else if e.detail == 1 {
                        if let Some(action) = app.hits.at(e.event_x as i32, e.event_y as i32) {
                            app.act(&action);
                        } else {
                            app.search_focus = false;
                            app.dirty = true;
                        }
                    }
                }
                Event::KeyPress(e) => {
                    if app.panel.is_some() {
                        if let Some(key) = markhor_appkit::decode_key(e.detail, u16::from(e.state)) {
                            let m = app.theme.metrics.clone();
                            let outcome = app.panel.as_mut().and_then(|p| p.key(&key, false, app.w, app.h, &m));
                            app.panel_outcome(outcome);
                        }
                        app.dirty = true;
                    } else if app.proc_picker {
                        if let Some(key) = markhor_appkit::decode_key(e.detail, u16::from(e.state)) {
                            match key {
                                Key::Escape => app.proc_picker = false,
                                _ => {
                                    markhor_appkit::edit_line(&mut app.proc_search, &mut app.proc_search_c, &key);
                                }
                            }
                            app.dirty = true;
                        }
                    } else if let Some(fk) = app.tracker.focus_key(&app.hits, e.detail, u16::from(e.state)) {
                        match fk {
                            markhor_appkit::FocusKey::Moved(a, kind) => {
                                app.search_focus = kind == markhor_appkit::HitKind::TextField && a == "field:search";
                            }
                            markhor_appkit::FocusKey::Activate(a) => app.act(&a),
                        }
                        app.dirty = true;
                    } else if let Some(key) = markhor_appkit::decode_key(e.detail, u16::from(e.state)) {
                        match key {
                            Key::Escape => app.search_focus = false,
                            Key::Down | Key::Up if !app.search_focus => {
                                app.follow = false;
                                if key == Key::Down {
                                    app.scroll += 1;
                                } else {
                                    app.scroll = app.scroll.saturating_sub(1);
                                }
                            }
                            Key::End => app.follow = true,
                            _ if app.search_focus => {
                                markhor_appkit::edit_line(&mut app.search, &mut app.search_c, &key);
                                app.scroll = 0;
                                app.selected = None;
                            }
                            _ => {}
                        }
                        app.dirty = true;
                    }
                }
                _ => {}
            }
        }
        if app.dirty {
            app.draw();
        }
        let _ = app.conn.flush();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}
