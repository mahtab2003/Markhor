// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-shortcuts — Shortcuts, the macOS Shortcuts equivalent.
//!
//! Automation builder: a library of shortcuts (coloured tiles),
//! each an ordered list of actions (open app, shell, notify,
//! wallpaper, volume, brightness, wait, if-file-exists, clipboard,
//! screenshot, Do Not Disturb, lock) with add/remove/reorder,
//! run-with-log, manual / hotkey (keybindings.toml) / schedule
//! (systemd user timer) triggers, a gallery of templates, and
//! JSON import/export. Engine + tests in engine.rs.
//!
//! CLI (used by the hotkey binding and the systemd timer):
//!   markhor-shortcuts --run <id-or-name>
//!   markhor-shortcuts --list
//!   markhor-shortcuts --export <path> | --import <path>

mod engine;

use engine::{Action, Shortcut};
use x11rb::connection::Connection as _;
use x11rb::protocol::Event;

use markhor_appkit::{Hits, Key};
use markhor_theme::{LiveTheme, Rgba};

#[derive(Clone, PartialEq)]
enum Focus {
    None,
    Name,
    Glyph,
    Hotkey,
    SchedTime,
    SchedDays,
    Arg(usize),
    Arg2(usize),
}

struct App {
    conn: markhor_x11::Conn,
    win: u32,
    w: i32,
    h: i32,
    theme: LiveTheme,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    list: Vec<Shortcut>,
    sel: usize,
    gallery_view: bool,
    focus: Focus,
    cursor: usize,
    log: Vec<String>,
    status: String,
    scroll: usize,
    panel: Option<markhor_appkit::OpenPanel>,
    panel_export: bool,
    run_rx: Option<std::sync::mpsc::Receiver<String>>,
    confirm_delete: bool,
    dirty: bool,
}

impl App {
    fn cur(&self) -> Option<&Shortcut> {
        self.list.get(self.sel)
    }
    fn cur_mut(&mut self) -> Option<&mut Shortcut> {
        self.list.get_mut(self.sel)
    }
    fn persist(&mut self) {
        if let Err(e) = engine::save(&self.list) {
            self.status = e;
        }
    }
    fn say(&mut self, msg: String) {
        self.status = msg.clone();
        self.log.push(msg);
        if self.log.len() > 200 {
            self.log.drain(..self.log.len() - 200);
        }
    }

    fn run_selected(&mut self) {
        let Some(s) = self.cur().cloned() else { return };
        if self.run_rx.is_some() {
            self.status = "A shortcut is already running".into();
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        self.run_rx = Some(rx);
        self.status = format!("Running {}…", s.name);
        std::thread::spawn(move || {
            let tx2 = tx.clone();
            let rep = engine::run_shortcut(&s, &mut |line| {
                let _ = tx2.send(line.to_string());
            });
            let _ = tx.send(format!("__DONE__ ok={}", rep.ok));
        });
    }

    fn open_panel(&mut self, export: bool) {
        let home = markhor_core::home_dir();
        let start = if home.join("Documents").is_dir() {
            home.join("Documents")
        } else {
            home
        };
        let mut spec = markhor_appkit::PanelSpec::open_file(
            if export {
                "Export Shortcuts"
            } else {
                "Import Shortcuts"
            },
            start,
        );
        spec.extensions = vec!["json".into()];
        spec.filter_label = "Shortcuts JSON".into();
        if export {
            spec.kind = markhor_appkit::PanelKind::SaveFile;
            spec.choose_label = "Export".into();
            spec.save_name = "shortcuts-export.json".into();
        } else {
            spec.choose_label = "Import".into();
        }
        self.panel_export = export;
        self.panel = Some(markhor_appkit::OpenPanel::new(spec));
        self.dirty = true;
    }

    fn panel_outcome(&mut self, outcome: Option<markhor_appkit::PanelOutcome>) {
        match outcome {
            Some(markhor_appkit::PanelOutcome::Chosen(path)) => {
                self.panel = None;
                if self.panel_export {
                    match markhor_core::write_atomic(&path, &engine::export_json(&self.list)) {
                        Ok(()) => self.say(format!(
                            "Exported {} shortcut(s) to {}",
                            self.list.len(),
                            markhor_core::display_path(&path)
                        )),
                        Err(e) => self.say(format!("Export failed: {}", e)),
                    }
                } else {
                    match std::fs::read_to_string(&path)
                        .map_err(|e| e.to_string())
                        .and_then(|t| engine::parse_import(&t))
                    {
                        Ok(imported) => {
                            let n = engine::merge_import(&mut self.list, imported);
                            self.persist();
                            self.say(format!(
                                "Imported {} shortcut(s) from {}",
                                n,
                                markhor_core::display_path(&path)
                            ));
                        }
                        Err(e) => self.say(format!("Import failed: {}", e)),
                    }
                }
            }
            Some(markhor_appkit::PanelOutcome::Cancelled) => self.panel = None,
            None => {}
        }
        self.dirty = true;
    }

    fn act(&mut self, action: &str) {
        self.confirm_delete = action == "delete" && self.confirm_delete;
        match action {
            "view:mine" => self.gallery_view = false,
            "view:gallery" => self.gallery_view = true,
            "new" => {
                let mut s = Shortcut::new("New Shortcut");
                s.color = engine::COLORS[self.list.len() % engine::COLORS.len()].into();
                s.actions
                    .push(Action::with2("notify", "Hello", "From my new shortcut"));
                self.list.push(s);
                self.sel = self.list.len() - 1;
                self.gallery_view = false;
                self.focus = Focus::Name;
                self.cursor = self.cur().map(|s| s.name.len()).unwrap_or(0);
                self.persist();
                self.status = "New shortcut — name it, then add actions".into();
            }
            "duplicate" => {
                if let Some(mut s) = self.cur().cloned() {
                    s.id = engine::new_id(&s.name);
                    s.name = format!("{} Copy", s.name);
                    self.list.push(s);
                    self.sel = self.list.len() - 1;
                    self.persist();
                    self.status = "Duplicated".into();
                }
            }
            "delete" => {
                if self.cur().is_some() {
                    if self.confirm_delete {
                        let s = self.list.remove(self.sel);
                        let _ = engine::remove_timer(&s);
                        self.sel = self.sel.min(self.list.len().saturating_sub(1));
                        self.confirm_delete = false;
                        self.persist();
                        self.say(format!("Deleted {}", s.name));
                    } else {
                        self.confirm_delete = true;
                        self.status = "Click Delete again to confirm".into();
                    }
                }
            }
            "run" => self.run_selected(),
            "import" => self.open_panel(false),
            "export" => self.open_panel(true),
            "field:name" => {
                self.focus = Focus::Name;
                self.cursor = self.cur().map(|s| s.name.len()).unwrap_or(0);
            }
            "field:glyph" => {
                self.focus = Focus::Glyph;
                self.cursor = self.cur().map(|s| s.glyph.len()).unwrap_or(0);
            }
            "field:hotkey" => {
                self.focus = Focus::Hotkey;
                self.cursor = self.cur().map(|s| s.hotkey.len()).unwrap_or(0);
            }
            "field:schedtime" => {
                self.focus = Focus::SchedTime;
                self.cursor = self.cur().map(|s| s.schedule_time.len()).unwrap_or(0);
            }
            "field:scheddays" => {
                self.focus = Focus::SchedDays;
                self.cursor = self.cur().map(|s| s.schedule_days.len()).unwrap_or(0);
            }
            "register-hotkey" => {
                if let Some(s) = self.cur().cloned() {
                    match engine::register_hotkey(&s) {
                        Ok(info) => self.say(info),
                        Err(e) => self.say(format!("Hotkey not registered: {}", e)),
                    }
                }
            }
            "install-timer" => {
                if let Some(s) = self.cur().cloned() {
                    match engine::install_timer(&s) {
                        Ok(info) => self.say(info),
                        Err(e) => self.say(format!("Timer not installed: {}", e)),
                    }
                }
            }
            "remove-timer" => {
                if let Some(s) = self.cur().cloned() {
                    let info = engine::remove_timer(&s);
                    self.say(info);
                }
            }
            a if a.starts_with("sel:") => {
                if let Ok(i) = a[4..].parse::<usize>() {
                    if i < self.list.len() {
                        self.sel = i;
                        self.gallery_view = false;
                        self.focus = Focus::None;
                    }
                }
            }
            a if a.starts_with("gallery-add:") => {
                if let Ok(i) = a["gallery-add:".len()..].parse::<usize>() {
                    if let Some(mut s) = engine::gallery().into_iter().nth(i) {
                        s.id = engine::new_id(&s.name);
                        let name = s.name.clone();
                        self.list.push(s);
                        self.sel = self.list.len() - 1;
                        self.gallery_view = false;
                        self.persist();
                        self.say(format!("Added {} from the gallery", name));
                    }
                }
            }
            a if a.starts_with("color:") => {
                let c = a[6..].to_string();
                if let Some(s) = self.cur_mut() {
                    s.color = c;
                }
                self.persist();
            }
            a if a.starts_with("trigger:") => {
                let t = a[8..].to_string();
                if let Some(s) = self.cur_mut() {
                    s.trigger = t;
                }
                self.persist();
                self.status = match self.cur().map(|s| s.trigger.as_str()) {
                    Some("hotkey") => "Set a chord (e.g. super+shift+m), then Register".into(),
                    Some("schedule") => "Set a time and days, then Install Timer".into(),
                    _ => "Runs when you press Run".into(),
                };
            }
            a if a.starts_with("add:") => {
                let kind = &a[4..];
                if let Some((k, _, def, _)) = engine::CATALOG.iter().find(|c| c.0 == kind) {
                    let act = Action::new(k, def);
                    if let Some(s) = self.cur_mut() {
                        s.actions.push(act);
                        self.status = format!("Added {}", engine::catalog_label(k));
                    }
                    self.persist();
                }
            }
            a if a.starts_with("up:") || a.starts_with("down:") || a.starts_with("del:") => {
                let (op, idx) = a.split_once(':').unwrap();
                if let Ok(i) = idx.parse::<usize>() {
                    if let Some(s) = self.cur_mut() {
                        match op {
                            "up" if i > 0 && i < s.actions.len() => s.actions.swap(i, i - 1),
                            "down" if i + 1 < s.actions.len() => s.actions.swap(i, i + 1),
                            "del" if i < s.actions.len() => {
                                s.actions.remove(i);
                            }
                            _ => {}
                        }
                    }
                    self.focus = Focus::None;
                    self.persist();
                }
            }
            a if a.starts_with("arg2:") => {
                if let Ok(i) = a[5..].parse::<usize>() {
                    self.focus = Focus::Arg2(i);
                    self.cursor = self
                        .cur()
                        .and_then(|s| s.actions.get(i))
                        .map(|x| x.arg2.len())
                        .unwrap_or(0);
                }
            }
            a if a.starts_with("arg:") => {
                if let Ok(i) = a[4..].parse::<usize>() {
                    self.focus = Focus::Arg(i);
                    self.cursor = self
                        .cur()
                        .and_then(|s| s.actions.get(i))
                        .map(|x| x.arg.len())
                        .unwrap_or(0);
                }
            }
            _ => {}
        }
        self.dirty = true;
    }

    fn key(&mut self, key: &Key) {
        if *key == Key::Escape {
            self.focus = Focus::None;
            self.dirty = true;
            return;
        }
        let focus = self.focus.clone();
        if focus == Focus::None {
            return;
        }
        // Edit a clone of the field text, write it back, persist.
        let mut text = match &focus {
            Focus::Name => self.cur().map(|s| s.name.clone()).unwrap_or_default(),
            Focus::Glyph => self.cur().map(|s| s.glyph.clone()).unwrap_or_default(),
            Focus::Hotkey => self.cur().map(|s| s.hotkey.clone()).unwrap_or_default(),
            Focus::SchedTime => self
                .cur()
                .map(|s| s.schedule_time.clone())
                .unwrap_or_default(),
            Focus::SchedDays => self
                .cur()
                .map(|s| s.schedule_days.clone())
                .unwrap_or_default(),
            Focus::Arg(i) => self
                .cur()
                .and_then(|s| s.actions.get(*i))
                .map(|a| a.arg.clone())
                .unwrap_or_default(),
            Focus::Arg2(i) => self
                .cur()
                .and_then(|s| s.actions.get(*i))
                .map(|a| a.arg2.clone())
                .unwrap_or_default(),
            Focus::None => String::new(),
        };
        if markhor_appkit::edit_line(&mut text, &mut self.cursor, key) {
            if let Some(s) = self.cur_mut() {
                match &focus {
                    Focus::Name => s.name = text,
                    Focus::Glyph => s.glyph = text.chars().take(2).collect(),
                    Focus::Hotkey => s.hotkey = text,
                    Focus::SchedTime => s.schedule_time = text,
                    Focus::SchedDays => s.schedule_days = text,
                    Focus::Arg(i) => {
                        if let Some(a) = s.actions.get_mut(*i) {
                            a.arg = text;
                        }
                    }
                    Focus::Arg2(i) => {
                        if let Some(a) = s.actions.get_mut(*i) {
                            a.arg2 = text;
                        }
                    }
                    Focus::None => {}
                }
            }
            self.persist();
            self.dirty = true;
        }
    }

    fn btn(
        &mut self,
        ctx: &cairo::Context,
        x: i32,
        y: i32,
        label: &str,
        action: &str,
        active: bool,
        disabled: bool,
        m: &markhor_theme::Metrics,
        t: &markhor_theme::Theme,
    ) -> i32 {
        let bw = markhor_appkit::button_width(ctx, label, m);
        let state = markhor_appkit::ControlState {
            disabled,
            ..Default::default()
        };
        markhor_appkit::button_state(
            ctx,
            &mut self.hits,
            x,
            y,
            bw,
            label,
            active,
            action,
            state,
            m,
            t,
        );
        bw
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
        let side_w = 248;

        // ---- sidebar ----
        markhor_render::fill_rounded(
            &ctx,
            0.0,
            0.0,
            side_w as f64,
            h as f64,
            0.0,
            t.colors.c(&t.colors.surface).with_alpha(0.55),
        );
        markhor_appkit::heading_box(&ctx, pad, 14, side_w - pad * 2, &m, &t, "Shortcuts");
        let mut y = 52;
        let bw = self.btn(
            &ctx,
            pad,
            y,
            "My Shortcuts",
            "view:mine",
            !self.gallery_view,
            false,
            &m,
            &t,
        );
        self.btn(
            &ctx,
            pad + bw + m.spacing_sm,
            y,
            "Gallery",
            "view:gallery",
            self.gallery_view,
            false,
            &m,
            &t,
        );
        y += m.field_height + m.spacing_md;
        let row_h = 46;
        let rows_fit = ((h - y - 120) / row_h).max(1) as usize;
        self.scroll = self.scroll.min(self.list.len().saturating_sub(1));
        for (vi, s) in self
            .list
            .iter()
            .skip(self.scroll)
            .take(rows_fit)
            .enumerate()
        {
            let i = self.scroll + vi;
            let ry = y + vi as i32 * row_h;
            if i == self.sel && !self.gallery_view {
                let (fill, _) = t.colors.accent_pair();
                markhor_render::fill_rounded(
                    &ctx,
                    (pad - 6) as f64,
                    ry as f64,
                    (side_w - pad * 2 + 12) as f64,
                    (row_h - 6) as f64,
                    m.selection_radius,
                    fill.with_alpha(0.22),
                );
            }
            // Colour tile with glyph (macOS Shortcuts look).
            markhor_render::fill_rounded(
                &ctx,
                pad as f64,
                (ry + 3) as f64,
                34.0,
                34.0,
                9.0,
                Rgba::rgb(&s.color),
            );
            markhor_render::draw_text_box_vcenter(
                &ctx,
                pad as f64,
                (ry + 3) as f64,
                34.0,
                34.0,
                &m.font_family,
                m.font_size + 2.0,
                markhor_render::Weight::Bold,
                Rgba::rgb("#ffffff"),
                &s.glyph,
                false,
            );
            markhor_render::draw_text_box(
                &ctx,
                (pad + 44) as f64,
                (ry + 4) as f64,
                (side_w - pad * 2 - 44) as f64,
                &m.font_family,
                m.font_size,
                markhor_render::Weight::Bold,
                t.colors.c(&t.colors.text),
                &s.name,
                false,
            );
            markhor_render::draw_text_box(
                &ctx,
                (pad + 44) as f64,
                (ry + 22) as f64,
                (side_w - pad * 2 - 44) as f64,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                &format!(
                    "{} actions · {}",
                    s.actions.len(),
                    match s.trigger.as_str() {
                        "hotkey" => format!("Hotkey {}", s.hotkey),
                        "schedule" => format!("Schedule {}", s.schedule_time),
                        _ => "Manual".to_string(),
                    }
                ),
                false,
            );
            self.hits.push(
                pad - 6,
                ry,
                side_w - pad * 2 + 12,
                row_h - 6,
                &format!("sel:{}", i),
            );
        }
        if self.list.is_empty() {
            markhor_render::draw_text_box(
                &ctx,
                pad as f64,
                y as f64,
                (side_w - pad * 2) as f64,
                &m.font_family,
                m.font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                "No shortcuts yet. Create one, or add a gallery template.",
                false,
            );
        }
        let by = h - 104;
        let bw = self.btn(&ctx, pad, by, "+ New", "new", false, false, &m, &t);
        self.btn(
            &ctx,
            pad + bw + m.spacing_sm,
            by,
            "Import",
            "import",
            false,
            false,
            &m,
            &t,
        );
        let bw = self.btn(
            &ctx,
            pad,
            by + m.field_height + m.spacing_sm,
            "Export",
            "export",
            false,
            false,
            &m,
            &t,
        );
        self.btn(
            &ctx,
            pad + bw + m.spacing_sm,
            by + m.field_height + m.spacing_sm,
            "Duplicate",
            "duplicate",
            false,
            self.cur().is_none(),
            &m,
            &t,
        );

        // ---- main ----
        let x0 = side_w + pad;
        let main_w = w - x0 - pad;
        if self.gallery_view {
            self.draw_gallery(&ctx, x0, main_w, h, &m, &t);
        } else if self.cur().is_some() {
            self.draw_editor(&ctx, x0, main_w, h, &m, &t);
        } else {
            markhor_render::draw_text_box(
                &ctx,
                x0 as f64,
                120.0,
                main_w as f64,
                &m.font_family,
                m.font_size + 4.0,
                markhor_render::Weight::Bold,
                t.colors.c(&t.colors.text),
                "No shortcut selected",
                false,
            );
            markhor_render::draw_text_box(
                &ctx,
                x0 as f64,
                150.0,
                main_w as f64,
                &m.font_family,
                m.font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                "Create a new shortcut or add one from the Gallery.",
                false,
            );
        }

        markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
        if let Some(panel) = &mut self.panel {
            panel.paint(&ctx, w, h, &m, &t);
        }
        drop(ctx);
        let mut surf = surf;
        markhor_render::present(&self.conn, self.win, &mut surf, 0, 0);
        self.dirty = false;
    }

    fn draw_gallery(
        &mut self,
        ctx: &cairo::Context,
        x0: i32,
        main_w: i32,
        h: i32,
        m: &markhor_theme::Metrics,
        t: &markhor_theme::Theme,
    ) {
        markhor_appkit::heading_box(ctx, x0, 14, 300, m, t, "Gallery");
        markhor_render::draw_text_box(
            ctx,
            x0 as f64,
            44.0,
            main_w as f64,
            &m.font_family,
            m.small_font_size,
            markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary),
            "Ready-made automations. Add one, then edit its actions like any shortcut.",
            false,
        );
        let cols = 3.max(1);
        let gap = m.spacing_md;
        let card_w = (main_w - gap * (cols - 1)) / cols;
        let card_h = 148;
        for (i, s) in engine::gallery().iter().enumerate() {
            let cx = x0 + (i as i32 % cols) * (card_w + gap);
            let cy = 74 + (i as i32 / cols) * (card_h + gap);
            if cy + card_h > h - 40 {
                break;
            }
            markhor_appkit::draw_card(
                ctx,
                cx as f64,
                cy as f64,
                card_w as f64,
                card_h as f64,
                m,
                t,
            );
            markhor_render::fill_rounded(
                ctx,
                (cx + 14) as f64,
                (cy + 14) as f64,
                40.0,
                40.0,
                11.0,
                Rgba::rgb(&s.color),
            );
            markhor_render::draw_text_box_vcenter(
                ctx,
                (cx + 14) as f64,
                (cy + 14) as f64,
                40.0,
                40.0,
                &m.font_family,
                m.font_size + 4.0,
                markhor_render::Weight::Bold,
                Rgba::rgb("#ffffff"),
                &s.glyph,
                false,
            );
            markhor_render::draw_text_box(
                ctx,
                (cx + 64) as f64,
                (cy + 18) as f64,
                (card_w - 78) as f64,
                &m.font_family,
                m.font_size,
                markhor_render::Weight::Bold,
                t.colors.c(&t.colors.text),
                &s.name,
                false,
            );
            let steps: Vec<&str> = s
                .actions
                .iter()
                .map(|a| engine::catalog_label(&a.kind))
                .collect();
            markhor_render::draw_text_box(
                ctx,
                (cx + 14) as f64,
                (cy + 64) as f64,
                (card_w - 28) as f64,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                &steps.join(" → "),
                false,
            );
            self.btn(
                ctx,
                cx + 14,
                cy + card_h - m.field_height - 12,
                "Add Shortcut",
                &format!("gallery-add:{}", i),
                false,
                false,
                m,
                t,
            );
        }
        markhor_appkit::draw_status_line(
            ctx,
            x0 as f64,
            (h - markhor_appkit::STATUS_LINE_BOTTOM) as f64,
            main_w as f64,
            if self.status.is_empty() {
                "Gallery templates are copied — editing one never changes the template."
            } else {
                &self.status
            },
            m,
            t,
        );
    }

    fn draw_editor(
        &mut self,
        ctx: &cairo::Context,
        x0: i32,
        main_w: i32,
        h: i32,
        m: &markhor_theme::Metrics,
        t: &markhor_theme::Theme,
    ) {
        let s = self.cur().cloned().unwrap();
        // Header: tile, name, glyph, colours, Run/Delete.
        markhor_render::fill_rounded(ctx, x0 as f64, 12.0, 44.0, 44.0, 12.0, Rgba::rgb(&s.color));
        markhor_render::draw_text_box_vcenter(
            ctx,
            x0 as f64,
            12.0,
            44.0,
            44.0,
            &m.font_family,
            m.font_size + 6.0,
            markhor_render::Weight::Bold,
            Rgba::rgb("#ffffff"),
            &s.glyph,
            false,
        );
        markhor_appkit::text_field(
            ctx,
            &mut self.hits,
            x0 + 56,
            14,
            260,
            &s.name,
            if self.focus == Focus::Name {
                self.cursor
            } else {
                s.name.len()
            },
            self.focus == Focus::Name,
            "Shortcut name",
            "field:name",
            m,
            t,
        );
        markhor_appkit::text_field(
            ctx,
            &mut self.hits,
            x0 + 324,
            14,
            52,
            &s.glyph,
            if self.focus == Focus::Glyph {
                self.cursor
            } else {
                s.glyph.len()
            },
            self.focus == Focus::Glyph,
            "Icon",
            "field:glyph",
            m,
            t,
        );
        let mut cx = x0 + 56;
        for c in engine::COLORS {
            markhor_render::fill_rounded(ctx, cx as f64, 50.0, 18.0, 18.0, 9.0, Rgba::rgb(c));
            if *c == s.color {
                markhor_render::stroke_rounded(
                    ctx,
                    cx as f64 - 2.0,
                    48.0,
                    22.0,
                    22.0,
                    11.0,
                    t.colors.c(&t.colors.text),
                    2.0,
                );
            }
            self.hits.push(cx - 2, 48, 22, 22, &format!("color:{}", c));
            cx += 26;
        }
        let running = self.run_rx.is_some();
        let mut bx = x0 + main_w;
        for (label, action, active, disabled) in [
            ("Delete", "delete", self.confirm_delete, false),
            (
                if running { "Running…" } else { "▶ Run" },
                "run",
                running,
                running,
            ),
        ] {
            let bw = markhor_appkit::button_width(ctx, label, m);
            bx -= bw;
            self.btn(ctx, bx, 14, label, action, active, disabled, m, t);
            bx -= m.spacing_sm;
        }

        // Trigger row.
        let mut y = 80;
        markhor_render::draw_text_box_vcenter(
            ctx,
            x0 as f64,
            y as f64,
            70.0,
            m.field_height as f64,
            &m.font_family,
            m.font_size,
            markhor_render::Weight::Bold,
            t.colors.c(&t.colors.text),
            "Trigger",
            false,
        );
        let mut tx = x0 + 74;
        for (label, trig) in [
            ("Manual", "manual"),
            ("Hotkey", "hotkey"),
            ("Schedule", "schedule"),
        ] {
            let bw = self.btn(
                ctx,
                tx,
                y,
                label,
                &format!("trigger:{}", trig),
                s.trigger == trig,
                false,
                m,
                t,
            );
            tx += bw + m.spacing_sm;
        }
        y += m.field_height + m.spacing_sm;
        match s.trigger.as_str() {
            "hotkey" => {
                markhor_appkit::text_field(
                    ctx,
                    &mut self.hits,
                    x0 + 74,
                    y,
                    220,
                    &s.hotkey,
                    if self.focus == Focus::Hotkey {
                        self.cursor
                    } else {
                        s.hotkey.len()
                    },
                    self.focus == Focus::Hotkey,
                    "super+shift+m",
                    "field:hotkey",
                    m,
                    t,
                );
                self.btn(
                    ctx,
                    x0 + 302,
                    y,
                    "Register Hotkey",
                    "register-hotkey",
                    false,
                    false,
                    m,
                    t,
                );
                markhor_render::draw_text_box(ctx, (x0 + 74) as f64, (y + m.field_height + 2) as f64,
                    (main_w - 74) as f64, &m.font_family, m.small_font_size,
                    markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary),
                    "Writes a [[binding]] command into keybindings.toml; the window manager grabs it globally and live-reloads.", false);
                y += m.field_height + 22;
            }
            "schedule" => {
                markhor_appkit::text_field(
                    ctx,
                    &mut self.hits,
                    x0 + 74,
                    y,
                    90,
                    &s.schedule_time,
                    if self.focus == Focus::SchedTime {
                        self.cursor
                    } else {
                        s.schedule_time.len()
                    },
                    self.focus == Focus::SchedTime,
                    "09:00",
                    "field:schedtime",
                    m,
                    t,
                );
                markhor_appkit::text_field(
                    ctx,
                    &mut self.hits,
                    x0 + 172,
                    y,
                    220,
                    &s.schedule_days,
                    if self.focus == Focus::SchedDays {
                        self.cursor
                    } else {
                        s.schedule_days.len()
                    },
                    self.focus == Focus::SchedDays,
                    "Mon,Tue,Wed,Thu,Fri (blank = daily)",
                    "field:scheddays",
                    m,
                    t,
                );
                let bw = self.btn(
                    ctx,
                    x0 + 400,
                    y,
                    "Install Timer",
                    "install-timer",
                    false,
                    false,
                    m,
                    t,
                );
                self.btn(
                    ctx,
                    x0 + 400 + bw + m.spacing_sm,
                    y,
                    "Remove Timer",
                    "remove-timer",
                    false,
                    false,
                    m,
                    t,
                );
                markhor_render::draw_text_box(ctx, (x0 + 74) as f64, (y + m.field_height + 2) as f64,
                    (main_w - 74) as f64, &m.font_family, m.small_font_size,
                    markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary),
                    "Installs a systemd user timer that runs this shortcut on schedule, even when the app is closed.", false);
                y += m.field_height + 22;
            }
            _ => {
                markhor_render::draw_text_box(
                    ctx,
                    (x0 + 74) as f64,
                    y as f64,
                    (main_w - 74) as f64,
                    &m.font_family,
                    m.small_font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary),
                    "Runs only when you press Run (or via markhor-shortcuts --run).",
                    false,
                );
                y += 22;
            }
        }

        // Actions.
        y += m.spacing_sm;
        markhor_appkit::draw_section_header(
            ctx,
            x0 as f64,
            y as f64,
            main_w as f64,
            "Actions",
            m,
            t,
        );
        y += 26;
        let log_h = 118;
        // Reserve two palette rows above the log so every
        // Add Action button stays visible (screenshot proof:
        // row 2 was painted under the log card).
        let palette_h = (m.field_height + 6) * 2;
        let actions_bottom = h - log_h - 36 - palette_h;
        let row_h = m.field_height + 14;
        let mut ay = y;
        if s.actions.is_empty() {
            markhor_render::draw_text_box(
                ctx,
                x0 as f64,
                ay as f64,
                main_w as f64,
                &m.font_family,
                m.font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                "No actions yet — add some below. They run top to bottom.",
                false,
            );
            ay += 24;
        }
        for (i, a) in s.actions.iter().enumerate() {
            if ay + row_h > actions_bottom {
                break;
            }
            markhor_appkit::draw_card(
                ctx,
                x0 as f64,
                ay as f64,
                main_w as f64,
                (row_h - 6) as f64,
                m,
                t,
            );
            markhor_render::draw_text_box_vcenter(
                ctx,
                (x0 + 10) as f64,
                ay as f64,
                24.0,
                (row_h - 6) as f64,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Bold,
                t.colors.c(&t.colors.text_secondary),
                &format!("{}", i + 1),
                false,
            );
            markhor_render::draw_text_box(
                ctx,
                (x0 + 36) as f64,
                (ay + 3) as f64,
                150.0,
                &m.font_family,
                m.font_size,
                markhor_render::Weight::Bold,
                t.colors.c(&t.colors.text),
                engine::catalog_label(&a.kind),
                false,
            );
            markhor_render::draw_text_box(
                ctx,
                (x0 + 36) as f64,
                (ay + 20) as f64,
                150.0,
                &m.font_family,
                m.small_font_size - 1.0,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                engine::catalog_hint(&a.kind),
                false,
            );
            let field_x = x0 + 192;
            let ctrl_w = 118;
            let field_w = if a.kind == "notify" {
                (main_w - 192 - ctrl_w - 8) / 2
            } else {
                main_w - 192 - ctrl_w - 8
            };
            markhor_appkit::text_field(
                ctx,
                &mut self.hits,
                field_x,
                ay + 6,
                field_w.max(60),
                &a.arg,
                if self.focus == Focus::Arg(i) {
                    self.cursor
                } else {
                    a.arg.len()
                },
                self.focus == Focus::Arg(i),
                engine::catalog_hint(&a.kind),
                &format!("arg:{}", i),
                m,
                t,
            );
            if a.kind == "notify" {
                markhor_appkit::text_field(
                    ctx,
                    &mut self.hits,
                    field_x + field_w + 8,
                    ay + 6,
                    field_w.max(60),
                    &a.arg2,
                    if self.focus == Focus::Arg2(i) {
                        self.cursor
                    } else {
                        a.arg2.len()
                    },
                    self.focus == Focus::Arg2(i),
                    "Body (optional)",
                    &format!("arg2:{}", i),
                    m,
                    t,
                );
            }
            let mut bx = x0 + main_w - ctrl_w + 6;
            for (label, op, disabled) in [
                ("↑", "up", i == 0),
                ("↓", "down", i + 1 >= s.actions.len()),
                ("✕", "del", false),
            ] {
                let bw = self.btn(
                    ctx,
                    bx,
                    ay + 6,
                    label,
                    &format!("{}:{}", op, i),
                    false,
                    disabled,
                    m,
                    t,
                );
                bx += bw + 4;
            }
            ay += row_h;
        }
        if s.actions.len() * row_h as usize > (actions_bottom - y).max(0) as usize {
            markhor_render::draw_text_box(
                ctx,
                x0 as f64,
                (actions_bottom - 16) as f64,
                main_w as f64,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                &format!(
                    "… {} actions total (enlarge the window to see all)",
                    s.actions.len()
                ),
                false,
            );
        }

        // Add-action palette (two rows of six).
        let pal_y = actions_bottom + 6;
        markhor_render::draw_text_box_vcenter(
            ctx,
            x0 as f64,
            pal_y as f64,
            86.0,
            m.field_height as f64,
            &m.font_family,
            m.font_size,
            markhor_render::Weight::Bold,
            t.colors.c(&t.colors.text),
            "Add Action",
            false,
        );
        let mut px = x0 + 90;
        let mut py = pal_y;
        for (kind, label, _, _) in engine::CATALOG {
            let bw = markhor_appkit::button_width(ctx, label, m);
            if px + bw > x0 + main_w {
                px = x0 + 90;
                py += m.field_height + 6;
            }
            self.btn(
                ctx,
                px,
                py,
                label,
                &format!("add:{}", kind),
                false,
                false,
                m,
                t,
            );
            px += bw + m.spacing_sm;
        }

        // Run log.
        let ly = h - log_h - 30;
        markhor_appkit::draw_card(
            ctx,
            x0 as f64,
            ly as f64,
            main_w as f64,
            (log_h - 6) as f64,
            m,
            t,
        );
        markhor_render::draw_text_box(
            ctx,
            (x0 + 12) as f64,
            (ly + 6) as f64,
            main_w as f64,
            &m.font_family,
            m.small_font_size,
            markhor_render::Weight::Bold,
            t.colors.c(&t.colors.text_secondary),
            "Run Log",
            false,
        );
        let lines = (log_h - 34) / 17;
        let start = self.log.len().saturating_sub(lines as usize);
        for (i, line) in self.log[start..].iter().enumerate() {
            markhor_render::draw_text_box(
                ctx,
                (x0 + 12) as f64,
                (ly + 24 + i as i32 * 17) as f64,
                (main_w - 24) as f64,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text),
                line,
                false,
            );
        }
        if self.log.is_empty() {
            markhor_render::draw_text_box(
                ctx,
                (x0 + 12) as f64,
                (ly + 24) as f64,
                main_w as f64,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                "Press Run — every action reports here.",
                false,
            );
        }
        markhor_appkit::draw_status_line(
            ctx,
            x0 as f64,
            (h - markhor_appkit::STATUS_LINE_BOTTOM) as f64,
            main_w as f64,
            if self.status.is_empty() {
                "Saved automatically to ~/.config/markhor/shortcuts.json"
            } else {
                &self.status
            },
            m,
            t,
        );
    }
}

fn cli(args: &[String]) -> Option<i32> {
    let has = |f: &str| args.iter().position(|a| a == f);
    if let Some(i) = has("--run") {
        let Some(want) = args.get(i + 1) else {
            eprintln!("Usage: markhor-shortcuts --run <id-or-name>");
            return Some(2);
        };
        let list = engine::load();
        let Some(s) = list
            .iter()
            .find(|s| &s.id == want || s.name.eq_ignore_ascii_case(want))
        else {
            eprintln!("No shortcut {:?}", want);
            return Some(1);
        };
        let rep = engine::run_shortcut(s, &mut |l| println!("{}", l));
        return Some(if rep.ok { 0 } else { 1 });
    }
    if has("--list").is_some() {
        for s in engine::load() {
            println!(
                "{}\t{}\t{} actions\t{}",
                s.id,
                s.name,
                s.actions.len(),
                s.trigger_label()
            );
        }
        return Some(0);
    }
    if let Some(i) = has("--export") {
        let Some(path) = args.get(i + 1) else {
            return Some(2);
        };
        return Some(
            match markhor_core::write_atomic(
                std::path::Path::new(path),
                &engine::export_json(&engine::load()),
            ) {
                Ok(()) => {
                    println!("Exported to {}", path);
                    0
                }
                Err(e) => {
                    eprintln!("export: {}", e);
                    1
                }
            },
        );
    }
    if let Some(i) = has("--import") {
        let Some(path) = args.get(i + 1) else {
            return Some(2);
        };
        let mut list = engine::load();
        return Some(
            match std::fs::read_to_string(path)
                .map_err(|e| e.to_string())
                .and_then(|t| engine::parse_import(&t))
            {
                Ok(imported) => {
                    let n = engine::merge_import(&mut list, imported);
                    match engine::save(&list) {
                        Ok(()) => {
                            println!("Imported {} shortcut(s)", n);
                            0
                        }
                        Err(e) => {
                            eprintln!("{}", e);
                            1
                        }
                    }
                }
                Err(e) => {
                    eprintln!("import: {}", e);
                    1
                }
            },
        );
    }
    None
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("Usage: markhor-shortcuts [--run <id-or-name> | --list | --export <path> | --import <path>]");
        return;
    }
    if let Some(code) = cli(&args) {
        std::process::exit(code);
    }
    let (conn, win, w, h) = markhor_appkit::open_window_sized(
        "markhor-shortcuts",
        "Shortcuts",
        "MARKHOR_SHORTCUTS_GEOMETRY",
        (120, 70, 1120, 720),
        markhor_appkit::WindowSize {
            min: (900, 600),
            max: None,
        },
    );
    let list = engine::load();
    let mut app = App {
        conn,
        win,
        w,
        h,
        theme: LiveTheme::new(),
        hits: Hits::default(),
        tracker: markhor_appkit::HoverTracker::new(),
        list,
        sel: 0,
        gallery_view: false,
        focus: Focus::None,
        cursor: 0,
        log: Vec::new(),
        status: String::new(),
        scroll: 0,
        panel: None,
        panel_export: false,
        run_rx: None,
        confirm_delete: false,
        dirty: true,
    };
    let menubar: markhor_appkit::appmenu::Menus = vec![
        (
            "File".into(),
            vec![
                ("New Shortcut".into(), "new".into()),
                ("Import…".into(), "import".into()),
                ("Export…".into(), "export".into()),
            ],
        ),
        (
            "Shortcut".into(),
            vec![
                ("Run".into(), "run".into()),
                ("Duplicate".into(), "duplicate".into()),
                ("Delete".into(), "delete".into()),
            ],
        ),
        (
            "View".into(),
            vec![
                ("My Shortcuts".into(), "view:mine".into()),
                ("Gallery".into(), "view:gallery".into()),
            ],
        ),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    println!("SHORTCUTS_READY shortcuts={}", app.list.len());
    markhor_core::log("markhor-shortcuts", "SHORTCUTS_READY");
    app.draw();
    loop {
        if app.theme.poll() {
            app.dirty = true;
        }
        if let Some(panel) = &mut app.panel {
            if panel.needs_tick() {
                app.dirty = true;
            }
        }
        if let Some(rx) = &app.run_rx {
            let mut done = false;
            while let Ok(line) = rx.try_recv() {
                if let Some(rest) = line.strip_prefix("__DONE__") {
                    app.status = if rest.contains("ok=true") {
                        "Finished".into()
                    } else {
                        "Stopped on error — see the run log".into()
                    };
                    done = true;
                } else {
                    app.log.push(line);
                }
                app.dirty = true;
            }
            if done {
                app.run_rx = None;
            }
        }
        if let Some(event) = markhor_appkit::poll_event(&app.conn) {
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
                    if e.window == app.win && (app.w != e.width as i32 || app.h != e.height as i32)
                    {
                        app.w = e.width as i32;
                        app.h = e.height as i32;
                        app.dirty = true;
                    }
                }
                Event::MotionNotify(e) => {
                    app.tracker.pointer = Some((e.event_x as i32, e.event_y as i32));
                    app.tracker
                        .apply_cursor(&app.conn, app.win, &app.hits, &app.theme.theme);
                }
                Event::ButtonPress(e) => {
                    if e.detail == 4 || e.detail == 5 {
                        if e.detail == 4 {
                            app.scroll = app.scroll.saturating_sub(1);
                        } else {
                            app.scroll += 1;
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
                        } else if let Some(action) = app.hits.at(e.event_x as i32, e.event_y as i32)
                        {
                            app.act(&action);
                        }
                    }
                }
                Event::KeyPress(e) => {
                    let ctrl = u16::from(e.state) & 4 != 0;
                    if let Some(key) = markhor_appkit::decode_key(e.detail, u16::from(e.state)) {
                        if app.panel.is_some() {
                            let m = app.theme.metrics.clone();
                            let outcome = app
                                .panel
                                .as_mut()
                                .and_then(|p| p.key(&key, ctrl, app.w, app.h, &m));
                            app.panel_outcome(outcome);
                        } else if ctrl {
                            match key {
                                Key::Char('n') => app.act("new"),
                                Key::Char('r') => app.act("run"),
                                _ => {}
                            }
                        } else {
                            app.key(&key);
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
