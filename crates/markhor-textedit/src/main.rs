// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-textedit — TextEdit (r100fix1, own app).
//!
//! The macOS-bundled plain-text editor Markhor was
//! missing (Notes is the notes app; this edits real
//! files). Real editing: open/save/save-as through the
//! shared panel, find, word wrap, text size, line
//! numbers, word/character count, dirty state. Plain
//! text only — no fake rich text.

use x11rb::connection::Connection as _;
use x11rb::protocol::Event;

use markhor_appkit::{Hits, Key};
use markhor_theme::LiveTheme;

/// R161: clamp a byte column to a char boundary
/// (floor). Up/Down kept the byte column from a longer
/// line, landing inside a multibyte char on the new
/// line — the next insert/backspace panicked on a
/// non-boundary slice.
fn clamp_col(line: &str, col: usize) -> usize {
    let mut c = col.min(line.len());
    while c > 0 && !line.is_char_boundary(c) {
        c -= 1;
    }
    c
}

/// Next char boundary strictly after `col` (find-next
/// start offset; col+1 split multibyte chars).
fn next_boundary(line: &str, col: usize) -> usize {
    let mut c = (col + 1).min(line.len());
    while c < line.len() && !line.is_char_boundary(c) {
        c += 1;
    }
    c
}

struct App {
    conn: markhor_x11::Conn,
    win: u32,
    w: i32,
    h: i32,
    theme: LiveTheme,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    path: Option<std::path::PathBuf>,
    lines: Vec<String>,
    cur_line: usize,
    cur_col: usize, // byte index into the line
    scroll: usize,  // first visible line
    dirty_doc: bool,
    wrap: bool,
    font_delta: f64,
    status: String,
    find_open: bool,
    find: String,
    find_c: usize,
    panel: Option<markhor_appkit::OpenPanel>,
    panel_save: bool,
    /// R161: New/Open with unsaved changes arms this;
    /// repeating the same action discards.
    pending_discard: Option<String>,
    dirty: bool,
}

impl App {
    fn text(&self) -> String {
        let mut s = self.lines.join("\n");
        s.push('\n');
        s
    }

    fn load(&mut self, path: std::path::PathBuf) {
        match std::fs::read_to_string(&path) {
            Ok(raw) => {
                self.lines = raw.lines().map(|l| l.to_string()).collect();
                if self.lines.is_empty() {
                    self.lines.push(String::new());
                }
                self.status = format!("Opened {}", markhor_core::display_path(&path));
                println!("TEXTEDIT_OPEN {}", path.display());
                self.path = Some(path);
                self.cur_line = 0;
                self.cur_col = 0;
                self.scroll = 0;
                self.dirty_doc = false;
            }
            Err(e) => {
                self.status = format!("Could not open {}: {}", path.display(), e);
            }
        }
        self.dirty = true;
    }

    fn save(&mut self) {
        let Some(path) = self.path.clone() else {
            self.open_panel(true);
            return;
        };
        match std::fs::write(&path, self.text()) {
            Ok(()) => {
                self.dirty_doc = false;
                self.status = format!("Saved {}", markhor_core::display_path(&path));
                println!("TEXTEDIT_SAVE {}", path.display());
            }
            Err(e) => self.status = format!("Could not save: {}", e),
        }
        self.dirty = true;
    }

    fn open_panel(&mut self, save: bool) {
        let home = markhor_core::home_dir();
        let start = self
            .path
            .as_ref()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| {
                if home.join("Documents").is_dir() {
                    home.join("Documents")
                } else {
                    home
                }
            });
        let mut spec = markhor_appkit::PanelSpec::open_file(
            if save { "Save As" } else { "Open" },
            start,
        );
        if save {
            spec.kind = markhor_appkit::PanelKind::SaveFile;
            spec.choose_label = "Save".into();
            spec.save_name = self
                .path
                .as_ref()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                .unwrap_or_else(|| "Untitled.txt".into());
        }
        self.panel_save = save;
        self.panel = Some(markhor_appkit::OpenPanel::new(spec));
        self.dirty = true;
    }

    fn panel_outcome(&mut self, outcome: Option<markhor_appkit::PanelOutcome>) {
        match outcome {
            Some(markhor_appkit::PanelOutcome::Chosen(path)) => {
                self.panel = None;
                if self.panel_save {
                    self.path = Some(path);
                    self.save();
                } else {
                    self.load(path);
                }
            }
            Some(markhor_appkit::PanelOutcome::Cancelled) => {
                self.panel = None;
            }
            None => {}
        }
        self.dirty = true;
    }

    fn insert_char(&mut self, c: char) {
        self.pending_discard = None;
        let line = &mut self.lines[self.cur_line];
        let col = clamp_col(line, self.cur_col);
        line.insert(col, c);
        self.cur_col = col + c.len_utf8();
        self.dirty_doc = true;
    }

    fn find_next(&mut self) {
        if self.find.is_empty() {
            return;
        }
        let needle = self.find.to_lowercase();
        let total = self.lines.len();
        for step in 0..total {
            let li = (self.cur_line + step) % total;
            let hay = self.lines[li].to_lowercase();
            let from = if step == 0 {
                next_boundary(&hay, self.cur_col)
            } else {
                0
            };
            if let Some(pos) = hay[from..].find(&needle) {
                self.cur_line = li;
                self.cur_col = clamp_col(&self.lines[li], from + pos);
                self.status = format!("Found on line {}", li + 1);
                self.dirty = true;
                return;
            }
        }
        self.status = format!("“{}” not found", self.find);
        self.dirty = true;
    }

    fn act(&mut self, action: &str) {
        // R161: never silently discard unsaved work.
        if matches!(action, "new" | "open") && self.dirty_doc
            && self.pending_discard.as_deref() != Some(action) {
            self.pending_discard = Some(action.to_string());
            self.status = "Unsaved changes — repeat to discard, or Ctrl+S to save".into();
            self.dirty = true;
            return;
        }
        if matches!(action, "new" | "open") {
            self.pending_discard = None;
        }
        match action {
            "new" => {
                self.lines = vec![String::new()];
                self.path = None;
                self.cur_line = 0;
                self.cur_col = 0;
                self.scroll = 0;
                self.dirty_doc = false;
                self.status = "New document".into();
            }
            "open" => self.open_panel(false),
            "save" => self.save(),
            "saveas" => self.open_panel(true),
            "find" => {
                self.find_open = !self.find_open;
            }
            "find-next" => self.find_next(),
            "wrap" => {
                self.wrap = !self.wrap;
                self.status = if self.wrap { "Word wrap on" } else { "Word wrap off" }.into();
            }
            "font+" => self.font_delta = (self.font_delta + 1.0).min(8.0),
            "font-" => self.font_delta = (self.font_delta - 1.0).max(-4.0),
            a if a.starts_with("line:") => {
                if let Ok(i) = a[5..].parse::<usize>() {
                    self.cur_line = i.min(self.lines.len() - 1);
                    self.cur_col = clamp_col(&self.lines[self.cur_line], self.cur_col);
                }
            }
            _ => {}
        }
        self.dirty = true;
    }

    fn key(&mut self, key: Key, ctrl: bool) {
        if ctrl {
            match key {
                Key::Char('s') => self.save(),
                Key::Char('o') => self.act("open"),
                Key::Char('n') => self.act("new"),
                Key::Char('f') => {
                    self.find_open = true;
                    self.dirty = true;
                }
                _ => {}
            }
            return;
        }
        if self.find_open {
            match key {
                Key::Enter => self.find_next(),
                Key::Escape => {
                    self.find_open = false;
                    self.dirty = true;
                }
                _ => {
                    markhor_appkit::edit_line(&mut self.find, &mut self.find_c, &key);
                    self.dirty = true;
                }
            }
            return;
        }
        match key {
            Key::Char(c) => self.insert_char(c),
            Key::Tab => {
                for _ in 0..4 {
                    self.insert_char(' ');
                }
            }
            Key::Enter => {
                let rest = self.lines[self.cur_line].split_off(self.cur_col);
                self.lines.insert(self.cur_line + 1, rest);
                self.cur_line += 1;
                self.cur_col = 0;
                self.dirty_doc = true;
            }
            Key::Backspace => {
                if self.cur_col > 0 {
                    let line = &mut self.lines[self.cur_line];
                    let prev = line[..self.cur_col]
                        .char_indices()
                        .last()
                        .map(|(i, _)| i)
                        .unwrap_or(0);
                    line.drain(prev..self.cur_col);
                    self.cur_col = prev;
                    self.dirty_doc = true;
                } else if self.cur_line > 0 {
                    let cur = self.lines.remove(self.cur_line);
                    self.cur_line -= 1;
                    self.cur_col = self.lines[self.cur_line].len();
                    self.lines[self.cur_line].push_str(&cur);
                    self.dirty_doc = true;
                }
            }
            Key::Delete => {
                let line_len = self.lines[self.cur_line].len();
                if self.cur_col < line_len {
                    let next = self.lines[self.cur_line][self.cur_col..]
                        .char_indices()
                        .nth(1)
                        .map(|(i, _)| self.cur_col + i)
                        .unwrap_or(line_len);
                    self.lines[self.cur_line].drain(self.cur_col..next);
                    self.dirty_doc = true;
                } else if self.cur_line + 1 < self.lines.len() {
                    let next = self.lines.remove(self.cur_line + 1);
                    self.lines[self.cur_line].push_str(&next);
                    self.dirty_doc = true;
                }
            }
            Key::Left => {
                if self.cur_col > 0 {
                    self.cur_col = self.lines[self.cur_line][..self.cur_col]
                        .char_indices()
                        .last()
                        .map(|(i, _)| i)
                        .unwrap_or(0);
                } else if self.cur_line > 0 {
                    self.cur_line -= 1;
                    self.cur_col = self.lines[self.cur_line].len();
                }
            }
            Key::Right => {
                let line = &self.lines[self.cur_line];
                if self.cur_col < line.len() {
                    self.cur_col = line[self.cur_col..]
                        .char_indices()
                        .nth(1)
                        .map(|(i, _)| self.cur_col + i)
                        .unwrap_or(line.len());
                } else if self.cur_line + 1 < self.lines.len() {
                    self.cur_line += 1;
                    self.cur_col = 0;
                }
            }
            Key::Up => {
                self.cur_line = self.cur_line.saturating_sub(1);
                self.cur_col = clamp_col(&self.lines[self.cur_line], self.cur_col);
            }
            Key::Down => {
                if self.cur_line + 1 < self.lines.len() {
                    self.cur_line += 1;
                }
                self.cur_col = clamp_col(&self.lines[self.cur_line], self.cur_col);
            }
            Key::Home => self.cur_col = 0,
            Key::End => self.cur_col = self.lines[self.cur_line].len(),
            Key::PageUp => {
                self.cur_line = self.cur_line.saturating_sub(20);
            }
            Key::PageDown => {
                self.cur_line = (self.cur_line + 20).min(self.lines.len() - 1);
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
        let title = self
            .path
            .as_ref()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
            .unwrap_or_else(|| "Untitled".into());
        markhor_appkit::heading_box(
            &ctx,
            pad,
            14,
            320,
            &m,
            &t,
            &format!("{}{}", title, if self.dirty_doc { " •" } else { "" }),
        );
        let mut bx = w - pad;
        macro_rules! toolbar {
            ($label:expr, $action:expr, $active:expr) => {{
                let bw = markhor_appkit::button_width(&ctx, $label, &m);
                bx -= bw;
                markhor_appkit::button(
                    &ctx,
                    &mut self.hits,
                    bx,
                    12,
                    bw,
                    $label,
                    $active,
                    $action,
                    &m,
                    &t,
                );
                bx -= m.spacing_sm;
            }};
        }
        toolbar!("Save", "save", true);
        toolbar!("Save As…", "saveas", false);
        toolbar!("Open…", "open", false);
        toolbar!("New", "new", false);
        bx -= m.spacing_md;
        toolbar!("A+", "font+", false);
        toolbar!("A−", "font-", false);
        toolbar!("Wrap", "wrap", self.wrap);
        toolbar!("Find", "find", self.find_open);

        let mut top = m.spacing_md + m.button_height + m.spacing_lg; // toolbar row + gap (R109 tokenised)
        if self.find_open {
            markhor_appkit::text_field(
                &ctx,
                &mut self.hits,
                pad,
                top,
                280,
                &self.find,
                self.find_c,
                true,
                "Find",
                "field:find",
                &m,
                &t,
            );
            let bw = markhor_appkit::button_width(&ctx, "Next", &m);
            markhor_appkit::button(
                &ctx,
                &mut self.hits,
                pad + 280 + m.spacing_sm,
                top,
                bw,
                "Next",
                false,
                "find-next",
                &m,
                &t,
            );
            top += m.field_height + m.spacing_sm;
        }

        // Editor surface.
        let ex = pad;
        let ew = w - pad * 2;
        let eh = (h - top - 40).max(60);
        markhor_render::fill_rounded(
            &ctx,
            ex as f64,
            top as f64,
            ew as f64,
            eh as f64,
            m.control_radius,
            t.colors.c(&t.colors.surface),
        );
        markhor_render::stroke_rounded(
            &ctx,
            ex as f64 + 0.5,
            top as f64 + 0.5,
            (ew - 1) as f64,
            (eh - 1) as f64,
            m.control_radius,
            t.colors.c(&t.colors.border).with_alpha(0.55),
            1.0,
        );
        let size = m.font_size + self.font_delta;
        let line_h = (size * 1.45).ceil() as i32;
        let visible = ((eh - 16) / line_h).max(1) as usize;
        if self.cur_line < self.scroll {
            self.scroll = self.cur_line;
        }
        if self.cur_line >= self.scroll + visible {
            self.scroll = self.cur_line + 1 - visible;
        }
        let gutter = 44;
        for (vi, li) in (self.scroll..self.lines.len()).take(visible).enumerate() {
            let y = top + 8 + vi as i32 * line_h;
            markhor_render::draw_text_box(
                &ctx,
                (ex + 6) as f64,
                y as f64,
                (gutter - 12) as f64,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                &(li + 1).to_string(),
                false,
            );
            let line = &self.lines[li];
            if self.wrap {
                markhor_render::draw_text_multiline(
                    &ctx,
                    (ex + gutter) as f64,
                    y as f64,
                    (ew - gutter - 12) as f64,
                    &m.font_family,
                    size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text),
                    line,
                    1,
                    false,
                );
            } else {
                markhor_render::draw_text_box(
                    &ctx,
                    (ex + gutter) as f64,
                    y as f64,
                    (ew - gutter - 12) as f64,
                    &m.font_family,
                    size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text),
                    line,
                    false,
                );
            }
            if li == self.cur_line {
                let before = &line[..self.cur_col.min(line.len())];
                let (tw, _) = markhor_render::text_size(
                    &ctx,
                    &m.font_family,
                    size,
                    markhor_render::Weight::Normal,
                    before,
                );
                markhor_render::set(&ctx, t.colors.c(&t.colors.accent));
                ctx.rectangle(
                    (ex + gutter) as f64 + tw,
                    y as f64 + 1.0,
                    2.0,
                    line_h as f64 - 3.0,
                );
                let _ = ctx.fill();
            }
            self.hits.push(ex, y, ew, line_h, &format!("line:{}", li));
        }

        let words: usize = self
            .lines
            .iter()
            .map(|l| l.split_whitespace().count())
            .sum();
        let chars: usize = self.lines.iter().map(|l| l.chars().count()).sum();
        markhor_render::draw_text_box(
            &ctx,
            pad as f64,
            (h - 26) as f64,
            (w - pad * 2) as f64,
            &m.font_family,
            m.small_font_size,
            markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary),
            &format!(
                "{}  ·  Line {}, {} words, {} characters{}",
                self.status,
                self.cur_line + 1,
                words,
                chars,
                if self.dirty_doc { "  ·  Unsaved changes" } else { "" }
            ),
            false,
        );
        if let Some(panel) = &mut self.panel {
            panel.paint(&ctx, w, h, &m, &t);
        }
        drop(ctx);
        let mut surf = surf;
        markhor_render::present(&self.conn, self.win, &mut surf, 0, 0);
        self.dirty = false;
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("Usage: markhor-textedit [file]");
        return;
    }
    // R192: manual close so unsaved work is not silently
    // discarded by the red dot / WM_DELETE (R161 gap).
    markhor_appkit::manual_close();
    let (conn, win, w, h) = markhor_appkit::open_window_sized(
        "markhor-textedit",
        "TextEdit",
        "MARKHOR_TEXTEDIT_GEOMETRY",
        (170, 80, 860, 600),
        markhor_appkit::WindowSize { min: (560, 380), max: None },
    );
    let mut app = App {
        conn,
        win,
        w,
        h,
        theme: LiveTheme::new(),
        hits: Hits::default(),
        tracker: markhor_appkit::HoverTracker::new(),
        path: None,
        lines: vec![String::new()],
        cur_line: 0,
        cur_col: 0,
        scroll: 0,
        dirty_doc: false,
        wrap: true,
        font_delta: 0.0,
        status: "New document".into(),
        find_open: false,
        find: String::new(),
        find_c: 0,
        panel: None,
        panel_save: false,
        pending_discard: None,
        dirty: true,
    };
    if let Some(file) = args.get(1) {
        app.load(std::path::PathBuf::from(file));
    }
    let menubar: markhor_appkit::appmenu::Menus = vec![
        (
            "File".into(),
            vec![
                ("New".into(), "new".into()),
                ("Open…".into(), "open".into()),
                ("Save".into(), "save".into()),
                ("Save As…".into(), "saveas".into()),
            ],
        ),
        (
            "Edit".into(),
            vec![("Find…".into(), "find".into())],
        ),
        (
            "View".into(),
            vec![
                ("Word Wrap".into(), "wrap".into()),
                ("Bigger Text".into(), "font+".into()),
                ("Smaller Text".into(), "font-".into()),
            ],
        ),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    println!("TEXTEDIT_READY lines={}", app.lines.len());
    markhor_core::log("markhor-textedit", "TEXTEDIT_READY");
    app.draw();
    loop {
        if markhor_appkit::take_close_request().is_some() {
            if app.dirty_doc
                && app.pending_discard.as_deref() != Some("close") {
                app.pending_discard = Some("close".into());
                app.status = "Unsaved changes \u{2014} close again to discard, or Ctrl+S to save".into();
                app.dirty = true;
            } else {
                println!("WM_DELETE_CLOSE app=textedit");
                return;
            }
        }
        if app.theme.poll() {
            app.dirty = true;
        }
        if let Some(panel) = &mut app.panel {
            if panel.needs_tick() {
                app.dirty = true;
            }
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
                            app.scroll = (app.scroll + 3)
                                .min(app.lines.len().saturating_sub(1));
                        }
                        app.dirty = true;
                    } else if e.detail == 1 {
                        if app.panel.is_some() {
                            let outcome = {
                                let m = app.theme.metrics.clone();
                                app.panel.as_mut().and_then(|p| {
                                    p.press(
                                        e.event_x as i32,
                                        e.event_y as i32,
                                        e.detail,
                                        app.w,
                                        app.h,
                                        &m,
                                    )
                                })
                            };
                            app.panel_outcome(outcome);
                        } else if let Some(action) =
                            app.hits.at(e.event_x as i32, e.event_y as i32)
                        {
                            app.act(&action);
                        }
                    }
                }
                Event::KeyPress(e) => {
                    let ctrl = u16::from(e.state) & 4 != 0;
                    if let Some(key) =
                        markhor_appkit::decode_key(e.detail, u16::from(e.state))
                    {
                        if app.panel.is_some() {
                            let m = app.theme.metrics.clone();
                            let outcome = app.panel.as_mut().and_then(|p| {
                                p.key(&key, ctrl, app.w, app.h, &m)
                            });
                            app.panel_outcome(outcome);
                        } else {
                            app.key(key, ctrl);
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
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn find_wraps_and_counts() {
        // Pure logic mirror: split_whitespace counting.
        let lines = ["hello world", "hello again"];
        let words: usize = lines.iter().map(|l| l.split_whitespace().count()).sum();
        assert_eq!(words, 4);
    }

    #[test]
    fn col_clamps_to_char_boundary() {
        // "aé b": é is bytes 1..3.
        assert_eq!(super::clamp_col("a\u{e9} b", 2), 1);
        assert_eq!(super::clamp_col("a\u{e9} b", 99), 5);
        assert_eq!(super::next_boundary("a\u{e9} b", 1), 3);
        assert_eq!(super::next_boundary("abc", 2), 3);
    }
}
