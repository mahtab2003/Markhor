// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-home — Home Hub.
//!
//! macOS Home equivalent, honestly local: rooms and
//! accessories (lights, switches, sensors, thermostats,
//! locks, fans) with persisted state, dashboard tiles,
//! scenes, and automation rules (time-of-day and
//! accessory-triggered). Real control happens only
//! through a user-configured HTTP endpoint template or
//! shell command per accessory (see model.rs) — there
//! is no cloud account, no HomeKit/Matter stack, and
//! accessories without an endpoint/command are
//! local-state-only, which the UI says out loud.
//! A Test button reads status back through the same
//! configured route.
//!
//! Demo: MARKHOR_HOME_DEMO=1 (or --demo) seeds Alex's
//! home in memory, writing nothing. State file
//! override: MARKHOR_HOME_FILE.

mod model;
mod ui;

use x11rb::connection::Connection as _;
use x11rb::protocol::Event;

use markhor_appkit::{Hits, Key};
use markhor_theme::LiveTheme;
use model::{Accessory, Home, Rule, Scene, SceneAction};
use ui::Icon;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Dashboard,
    Scenes,
    Automations,
    Accessory,
}

#[derive(Clone, Copy, PartialEq)]
enum Focus {
    None,
    RoomField,
    SceneName,
    Form(usize),
    RuleForm(usize), // 0 name, 1 time
}

struct App {
    conn: markhor_x11::Conn,
    win: u32,
    w: i32,
    h: i32,
    theme: LiveTheme,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    home: Home,
    path: std::path::PathBuf,
    demo: bool,
    tab: Tab,
    room_filter: String, // "All" or room name
    selected: Option<String>,
    form: [String; 7], // name room endpoint cmd_on cmd_off cmd_status kind
    form_c: [usize; 7],
    room_field: String,
    room_c: usize,
    scene_name: String,
    scene_c: usize,
    selected_rule: Option<String>,
    rule_form: [String; 2],
    rule_c: [usize; 2],
    focus: Focus,
    scroll: usize,
    status: String,
    error: String,
    confirm_delete: bool,
    results: std::sync::mpsc::Receiver<String>,
    result_tx: std::sync::mpsc::Sender<String>,
    last_rule_check: std::time::Instant,
    dirty: bool,
}

impl App {
    fn persist(&mut self) {
        if self.demo {
            return;
        }
        if let Err(e) = model::save(&self.path, &self.home) {
            self.error = format!("Could not save: {}", e);
        }
    }

    fn select(&mut self, id: &str) {
        if let Some(a) = self.home.accessory(id).cloned() {
            self.selected = Some(a.id.clone());
            self.form = [a.name, a.room, a.endpoint, a.cmd_on, a.cmd_off, a.cmd_status, a.kind];
            self.form_c = self.form.each_ref().map(|s| s.len());
            self.confirm_delete = false;
        }
    }

    fn select_rule(&mut self, id: &str) {
        if let Some(r) = self.home.rules.iter().find(|r| r.id == id).cloned() {
            self.selected_rule = Some(r.id.clone());
            self.rule_form = [r.name, r.time];
            self.rule_c = self.rule_form.each_ref().map(|s| s.len());
        }
    }

    /// Run an accessory's control hook off-thread; the
    /// result lands in the status line. Model state is
    /// already updated (optimistic, like Home).
    fn drive(&self, id: &str) {
        if let Some(acc) = self.home.accessory(id).cloned() {
            let tx = self.result_tx.clone();
            std::thread::spawn(move || {
                let msg = match model::control(&acc) {
                    Ok(m) => m,
                    Err(e) => format!("{}: control failed — {}", acc.name, e),
                };
                let _ = tx.send(msg);
            });
        }
    }

    fn set_accessory(&mut self, id: &str, on: bool, value: Option<f64>, depth: usize) {
        let changed = if let Some(acc) = self.home.accessory_mut(id) {
            let was = acc.on;
            acc.on = on;
            if let Some(v) = value {
                acc.value = v;
            }
            was != on
        } else {
            false
        };
        self.drive(id);
        self.persist();
        if changed && depth < 4 {
            self.fire_triggers(id, on, depth + 1);
        }
    }

    fn fire_triggers(&mut self, accessory_id: &str, on: bool, depth: usize) {
        for rule_id in model::matching_trigger_rules(&self.home, accessory_id, on) {
            self.run_rule(&rule_id, depth);
        }
    }

    fn run_rule(&mut self, rule_id: &str, depth: usize) {
        let Some(rule) = self.home.rules.iter().find(|r| r.id == rule_id).cloned() else {
            return;
        };
        self.status = format!("Automation: {}", rule.name);
        if !rule.scene.is_empty() {
            self.apply_scene(&rule.scene.clone(), depth);
        } else if !rule.target_accessory.is_empty() {
            let target = rule.target_accessory.clone();
            self.set_accessory(&target, rule.target_on, None, depth);
        }
    }

    fn apply_scene(&mut self, scene_id: &str, depth: usize) {
        let name = self.home.scenes.iter().find(|s| s.id == scene_id)
            .map(|s| s.name.clone()).unwrap_or_default();
        let changed = model::apply_scene(&mut self.home, scene_id);
        for id in &changed {
            self.drive(id);
        }
        self.persist();
        self.status = format!("Scene “{}” applied ({} changed)", name, changed.len());
        if depth < 4 {
            for id in changed {
                if let Some(on) = self.home.accessory(&id).map(|a| a.on) {
                    self.fire_triggers(&id, on, depth + 1);
                }
            }
        }
    }

    fn check_time_rules(&mut self) {
        let now = markhor_appkit::now_local();
        let hhmm = format!("{:02}:{:02}", now.h, now.mi);
        let today = format!("{:04}-{:02}-{:02}", now.date.y, now.date.m, now.date.d);
        for rule_id in model::due_time_rules(&self.home, &hhmm, &today) {
            if let Some(r) = self.home.rules.iter_mut().find(|r| r.id == rule_id) {
                r.last_fired = today.clone();
            }
            self.persist();
            self.run_rule(&rule_id, 0);
        }
    }

    fn save_form(&mut self) {
        if let Some(id) = self.selected.clone() {
            let room = if self.form[1].trim().is_empty() {
                "Home".to_string()
            } else {
                self.form[1].trim().to_string()
            };
            self.home.ensure_room(&room);
            if let Some(a) = self.home.accessory_mut(&id) {
                a.name = if self.form[0].trim().is_empty() {
                    "Accessory".into()
                } else {
                    self.form[0].trim().to_string()
                };
                a.room = room;
                a.endpoint = self.form[2].trim().to_string();
                a.cmd_on = self.form[3].clone();
                a.cmd_off = self.form[4].clone();
                a.cmd_status = self.form[5].clone();
                a.kind = self.form[6].clone();
            }
            self.persist();
            self.status = "Accessory saved".into();
        }
    }

    fn save_rule_form(&mut self) {
        if let Some(id) = self.selected_rule.clone() {
            if let Some(r) = self.home.rules.iter_mut().find(|r| r.id == id) {
                r.name = if self.rule_form[0].trim().is_empty() {
                    "Automation".into()
                } else {
                    self.rule_form[0].trim().to_string()
                };
                if markhor_appkit::parse_time(self.rule_form[1].trim()).is_some() {
                    r.time = self.rule_form[1].trim().to_string();
                }
            }
            self.persist();
            self.status = "Automation saved".into();
        }
    }

    fn act(&mut self, action: &str) {
        match action {
            "tab:dashboard" => self.tab = Tab::Dashboard,
            "tab:scenes" => self.tab = Tab::Scenes,
            "tab:automations" => self.tab = Tab::Automations,
            "tab:accessory" => self.tab = Tab::Accessory,
            "field:room" => self.focus = Focus::RoomField,
            "field:scene" => self.focus = Focus::SceneName,
            "add-room" => {
                let room = self.room_field.trim().to_string();
                if !room.is_empty() {
                    self.home.ensure_room(&room);
                    self.room_filter = room;
                    self.room_field.clear();
                    self.room_c = 0;
                    self.persist();
                }
            }
            "add-accessory" => {
                let room = if self.room_filter == "All" {
                    self.home.rooms.first().cloned().unwrap_or_else(|| "Home".into())
                } else {
                    self.room_filter.clone()
                };
                self.home.ensure_room(&room);
                let acc = Accessory {
                    id: model::new_id(),
                    name: "New Light".into(),
                    room,
                    ..Default::default()
                };
                let id = acc.id.clone();
                self.home.accessories.push(acc);
                self.select(&id);
                self.tab = Tab::Accessory;
                self.focus = Focus::Form(0);
                self.persist();
            }
            "save" => self.save_form(),
            "delete" => {
                if self.confirm_delete {
                    if let Some(id) = self.selected.take() {
                        self.home.accessories.retain(|a| a.id != id);
                        for s in &mut self.home.scenes {
                            s.actions.retain(|a| a.accessory != id);
                        }
                        self.persist();
                        self.tab = Tab::Dashboard;
                        self.status = "Accessory deleted".into();
                    }
                    self.confirm_delete = false;
                } else {
                    self.confirm_delete = true;
                    self.status = "Click delete again to confirm".into();
                }
            }
            "kind" => {
                let i = model::KINDS.iter().position(|k| *k == self.form[6]).unwrap_or(0);
                self.form[6] = model::KINDS[(i + 1) % model::KINDS.len()].into();
            }
            "test" => {
                // Save first so the test uses what is typed.
                self.save_form();
                if let Some(id) = self.selected.clone() {
                    if let Some(acc) = self.home.accessory(&id).cloned() {
                        let tx = self.result_tx.clone();
                        self.status = format!("Testing {}…", acc.name);
                        std::thread::spawn(move || {
                            let msg = match model::read_status(&acc) {
                                Ok((on, value)) => format!(
                                    "{} status: {}{}",
                                    acc.name,
                                    on.map(|o| if o { "on" } else { "off" }).unwrap_or("unknown"),
                                    value.map(|v| format!(", value {}", v)).unwrap_or_default()
                                ),
                                Err(e) => format!("{} test failed — {}", acc.name, e),
                            };
                            let _ = tx.send(msg);
                        });
                    }
                }
            }
            "drive" => {
                self.save_form();
                if let Some(id) = self.selected.clone() {
                    self.drive(&id);
                    self.status = "Sending control…".into();
                }
            }
            "capture-scene" => {
                let name = if self.scene_name.trim().is_empty() {
                    format!("Scene {}", self.home.scenes.len() + 1)
                } else {
                    self.scene_name.trim().to_string()
                };
                let actions = self.home.accessories.iter().map(|a| SceneAction {
                    accessory: a.id.clone(), on: a.on, value: a.value,
                }).collect();
                self.home.scenes.push(Scene { id: model::new_id(), name: name.clone(), actions });
                self.scene_name.clear();
                self.scene_c = 0;
                self.persist();
                self.status = format!("Scene “{}” captured from current state", name);
            }
            "add-rule" => {
                let first_acc = self.home.accessories.first().map(|a| a.id.clone()).unwrap_or_default();
                let first_scene = self.home.scenes.first().map(|s| s.id.clone()).unwrap_or_default();
                let rule = Rule {
                    id: model::new_id(),
                    name: "New Automation".into(),
                    trigger_accessory: first_acc.clone(),
                    target_accessory: first_acc,
                    scene: first_scene,
                    ..Default::default()
                };
                let id = rule.id.clone();
                self.home.rules.push(rule);
                self.select_rule(&id);
                self.persist();
            }
            "save-rule" => self.save_rule_form(),
            a if a.starts_with("room:") => {
                self.room_filter = a[5..].to_string();
                self.scroll = 0;
                self.tab = Tab::Dashboard;
            }
            a if a.starts_with("toggle:") => {
                let id = a[7..].to_string();
                if let Some(on) = self.home.accessory(&id).map(|x| x.on) {
                    self.selected = Some(id.clone());
                    self.set_accessory(&id, !on, None, 0);
                }
            }
            a if a.starts_with("value:") => {
                // value:<id>:<delta>
                if let Some((id, delta)) = a[6..].rsplit_once(':') {
                    if let Ok(d) = delta.parse::<f64>() {
                        if let Some(acc) = self.home.accessory_mut(id) {
                            let (lo, hi) = if acc.kind == "Thermostat" { (5.0, 35.0) } else { (0.0, 100.0) };
                            acc.value = (acc.value + d).clamp(lo, hi);
                            if acc.value > 0.0 && acc.kind != "Sensor" {
                                acc.on = true;
                            }
                        }
                        let id = id.to_string();
                        self.drive(&id);
                        self.persist();
                    }
                }
            }
            a if a.starts_with("select:") => {
                self.select(&a[7..]);
                self.tab = Tab::Accessory;
            }
            a if a.starts_with("scene:") => {
                let id = a[6..].to_string();
                self.apply_scene(&id, 0);
            }
            a if a.starts_with("scene-delete:") => {
                let id = &a[13..];
                self.home.scenes.retain(|s| s.id != id);
                self.persist();
                self.status = "Scene deleted".into();
            }
            a if a.starts_with("rule:") => self.select_rule(&a[5..]),
            a if a.starts_with("rule-toggle:") => {
                let id = &a[12..];
                if let Some(r) = self.home.rules.iter_mut().find(|r| r.id == id) {
                    r.enabled = !r.enabled;
                }
                self.persist();
            }
            a if a.starts_with("rule-delete:") => {
                let id = &a[12..];
                self.home.rules.retain(|r| r.id != id);
                if self.selected_rule.as_deref() == Some(id) {
                    self.selected_rule = None;
                }
                self.persist();
                self.status = "Automation deleted".into();
            }
            a if a.starts_with("rule-cycle:") => {
                self.save_rule_form();
                if let Some(id) = self.selected_rule.clone() {
                    let acc_ids: Vec<String> = self.home.accessories.iter().map(|x| x.id.clone()).collect();
                    let scene_ids: Vec<String> = self.home.scenes.iter().map(|x| x.id.clone()).collect();
                    if let Some(r) = self.home.rules.iter_mut().find(|r| r.id == id) {
                        match &a[11..] {
                            "kind" => {
                                r.kind = if r.kind == "time" { "trigger".into() } else { "time".into() };
                            }
                            "trigger" => {
                                r.trigger_accessory = next_in(&acc_ids, &r.trigger_accessory);
                            }
                            "trigger-on" => r.trigger_on = !r.trigger_on,
                            "scene" => {
                                // Cycle scenes, then "one accessory" (empty).
                                let mut opts = scene_ids.clone();
                                opts.push(String::new());
                                r.scene = next_in(&opts, &r.scene);
                            }
                            "target" => {
                                r.target_accessory = next_in(&acc_ids, &r.target_accessory);
                            }
                            "target-on" => r.target_on = !r.target_on,
                            _ => {}
                        }
                    }
                    self.persist();
                }
            }
            a if a.starts_with("field:form:") => {
                if let Ok(i) = a[11..].parse::<usize>() {
                    self.focus = Focus::Form(i);
                }
            }
            a if a.starts_with("field:rule:") => {
                if let Ok(i) = a[11..].parse::<usize>() {
                    self.focus = Focus::RuleForm(i);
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
        let hovered = self.tracker.hovered(&self.hits);
        let pad = m.spacing_lg;
        let side_w = 232.min(w / 3);
        // Sidebar: rooms.
        markhor_render::set(&ctx, t.colors.c(&t.colors.surface).with_alpha(0.55));
        ctx.rectangle(0.0, 0.0, side_w as f64, h as f64);
        let _ = ctx.fill();
        markhor_appkit::draw_hairline_v(&ctx, side_w as f64, 0.0, h as f64, &t);
        markhor_appkit::heading_box(&ctx, pad, 14, side_w - pad - 40, &m, &t, "Home");
        ui::icon_button(&ctx, &mut self.hits, side_w - pad - 30, 12, Icon::Plus,
            "add-accessory", false, false, hovered.as_deref(), &m, &t);
        let on_count = self.home.accessories.iter().filter(|a| a.on).count();
        markhor_render::draw_text_box_vcenter(&ctx, pad as f64, 46.0, (side_w - pad * 2) as f64, 20.0,
            &m.font_family, m.small_font_size, markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary),
            &format!("{} accessories · {} on", self.home.accessories.len(), on_count), false);
        let mut y = 78;
        let mut rooms = vec!["All".to_string()];
        rooms.extend(self.home.rooms.clone());
        for room in &rooms {
            let active = &self.room_filter == room && self.tab == Tab::Dashboard;
            if active {
                let (fill, _) = t.colors.accent_pair();
                markhor_render::fill_rounded(&ctx, (pad - 6) as f64, y as f64,
                    (side_w - pad * 2 + 12) as f64, 34.0, m.selection_radius, fill.with_alpha(0.22));
            }
            ui::draw_icon(&ctx, if room == "All" { Icon::Home } else { Icon::Room },
                pad as f64, (y + 7) as f64, 20.0, t.colors.c(&t.colors.text_secondary));
            let count = if room == "All" {
                self.home.accessories.len()
            } else {
                self.home.accessories.iter().filter(|a| &a.room == room).count()
            };
            markhor_render::draw_text_box_vcenter(&ctx, (pad + 30) as f64, y as f64,
                (side_w - pad * 2 - 56) as f64, 34.0, &m.font_family, m.font_size,
                markhor_render::Weight::Normal, t.colors.c(&t.colors.text), room, false);
            markhor_appkit::draw_sidebar_count(&ctx, (side_w - pad) as f64, y as f64,
                34.0, count, &m, &t);
            self.hits.push(pad - 6, y, side_w - pad * 2 + 12, 34, &format!("room:{}", room));
            y += 40;
        }
        y += 8;
        markhor_appkit::text_field(&ctx, &mut self.hits, pad, y, side_w - pad * 2 - 38,
            &self.room_field, self.room_c, self.focus == Focus::RoomField,
            "New room", "field:room", &m, &t);
        ui::icon_button(&ctx, &mut self.hits, side_w - pad - 30, y, Icon::Plus, "add-room",
            false, self.room_field.trim().is_empty(), hovered.as_deref(), &m, &t);
        // Main pane header: tabs.
        let dx = side_w + pad;
        let dw = w - dx - pad;
        let labels = ["Dashboard", "Scenes", "Automations", "Accessory"];
        let widths = [108, 80, 116, 96];
        let sel = match self.tab {
            Tab::Dashboard => 0, Tab::Scenes => 1, Tab::Automations => 2, Tab::Accessory => 3,
        };
        let rects = markhor_appkit::draw_segmented(&ctx, dx, 12, 28, &widths, &labels, sel,
            m.small_font_size, None, &m, &t);
        for (i, (rx, ry, rw, rh)) in rects.iter().enumerate() {
            self.hits.push(*rx, *ry, *rw, *rh,
                ["tab:dashboard", "tab:scenes", "tab:automations", "tab:accessory"][i]);
        }
        let top = 56;
        match self.tab {
            Tab::Dashboard => self.draw_dashboard(&ctx, dx, top, dw, h, &m, &t, hovered.as_deref()),
            Tab::Scenes => self.draw_scenes(&ctx, dx, top, dw, &m, &t, hovered.as_deref()),
            Tab::Automations => self.draw_automations(&ctx, dx, top, dw, h, &m, &t, hovered.as_deref()),
            Tab::Accessory => self.draw_accessory(&ctx, dx, top, dw, &m, &t, hovered.as_deref()),
        }
        let status = if !self.error.is_empty() { self.error.clone() } else { self.status.clone() };
        markhor_appkit::draw_status_line(&ctx, pad as f64,
            (h - markhor_appkit::STATUS_LINE_BOTTOM) as f64, (w - pad * 2) as f64, &status, &m, &t);
        markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
        drop(ctx);
        let mut surf = surf;
        markhor_render::present(&self.conn, self.win, &mut surf, 0, 0);
        self.dirty = false;
    }

    fn draw_dashboard(&mut self, ctx: &cairo::Context, dx: i32, top: i32, dw: i32, h: i32,
                      m: &markhor_theme::Metrics, t: &markhor_theme::Theme, hovered: Option<&str>) {
        let items: Vec<Accessory> = self.home.accessories.iter()
            .filter(|a| self.room_filter == "All" || a.room == self.room_filter)
            .cloned().collect();
        if items.is_empty() {
            markhor_render::draw_text_multiline(ctx, dx as f64, (top + 40) as f64, dw as f64,
                &m.font_family, m.font_size, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                "No accessories here yet. Click + to add one, then give it an\nHTTP endpoint or shell command to control real hardware.", 4, true);
            return;
        }
        let cols: i32 = if dw >= 620 { 3 } else { 2 };
        let gap = 14;
        let tile_w = (dw - gap * (cols - 1)) / cols;
        let tile_h = 122;
        let rows_visible = ((h - top - 44) / (tile_h + gap)).max(1) as usize;
        self.scroll = self.scroll.min(items.len().saturating_sub(1));
        for (vi, acc) in items.iter().skip(self.scroll * cols as usize).take(rows_visible * cols as usize).enumerate() {
            let col = (vi as i32) % cols;
            let row = (vi as i32) / cols;
            let x = dx + col * (tile_w + gap);
            let y = top + row * (tile_h + gap);
            markhor_appkit::draw_card(ctx, x as f64, y as f64, tile_w as f64, tile_h as f64, m, t);
            // Icon disc, accent when on.
            let (disc, ink) = if acc.on {
                t.colors.accent_pair()
            } else {
                (t.colors.c(&t.colors.border).with_alpha(0.45), t.colors.c(&t.colors.text_secondary))
            };
            ctx.new_path();
            ctx.arc((x + 30) as f64, (y + 30) as f64, 17.0, 0.0, std::f64::consts::TAU);
            markhor_render::set(ctx, disc);
            let _ = ctx.fill();
            ui::draw_icon(ctx, kind_icon(&acc.kind), (x + 19) as f64, (y + 19) as f64, 22.0, ink);
            markhor_render::draw_text_box_vcenter(ctx, (x + 56) as f64, (y + 10) as f64,
                (tile_w - 66) as f64, 22.0, &m.font_family, m.font_size,
                markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &acc.name, false);
            markhor_render::draw_text_box_vcenter(ctx, (x + 56) as f64, (y + 31) as f64,
                (tile_w - 66) as f64, 20.0, &m.font_family, m.small_font_size,
                markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary),
                &format!("{} · {}", acc.room, acc.kind), false);
            // State + value.
            let state = if acc.kind == "Sensor" {
                format!("Reading {}", acc.value_label())
            } else if acc.on {
                format!("On{}", if acc.value_label().is_empty() { String::new() }
                       else { format!(" · {}", acc.value_label()) })
            } else {
                "Off".to_string()
            };
            markhor_render::draw_text_box_vcenter(ctx, (x + 14) as f64, (y + 62) as f64,
                (tile_w - 80) as f64, 22.0, &m.font_family, m.font_size,
                markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &state, false);
            if acc.kind != "Sensor" {
                markhor_appkit::draw_switch(ctx, (x + tile_w - 58) as f64, (y + 60) as f64,
                    if acc.on { 1.0 } else { 0.0 },
                    markhor_appkit::ControlState::default(), m, t);
                self.hits.push(x + tile_w - 62, y + 56, 56, 32, &format!("toggle:{}", acc.id));
            }
            // Value steppers for dimmable / thermostat.
            if matches!(acc.kind.as_str(), "Light" | "Fan" | "Thermostat") {
                let step = if acc.kind == "Thermostat" { 1 } else { 10 };
                ui::icon_button(ctx, &mut self.hits, x + 10, y + tile_h - 38, Icon::Minus,
                    &format!("value:{}:-{}", acc.id, step), false, false, hovered, m, t);
                ui::icon_button(ctx, &mut self.hits, x + 44, y + tile_h - 38, Icon::Plus,
                    &format!("value:{}:{}", acc.id, step), false, false, hovered, m, t);
                let frac = if acc.kind == "Thermostat" {
                    (acc.value - 5.0) / 30.0
                } else {
                    acc.value / 100.0
                };
                markhor_appkit::draw_progress_bar(ctx, (x + 84) as f64, (y + tile_h - 26) as f64,
                    (tile_w - 98) as f64, frac.clamp(0.0, 1.0), t);
            } else if !acc.has_control() {
                markhor_render::draw_text_box_vcenter(ctx, (x + 14) as f64, (y + tile_h - 36) as f64,
                    (tile_w - 28) as f64, 20.0, &m.font_family, m.small_font_size,
                    markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary),
                    "Local state only", false);
            }
            // Tile body selects -> Accessory tab (registered
            // last would win; register under controls by
            // pushing first is impossible here, so the
            // header area is the select hit).
            self.hits.push(x + 8, y + 6, tile_w - 16, 48, &format!("select:{}", acc.id));
        }
    }

    fn draw_scenes(&mut self, ctx: &cairo::Context, dx: i32, top: i32, dw: i32,
                   m: &markhor_theme::Metrics, t: &markhor_theme::Theme, hovered: Option<&str>) {
        let mut y = top;
        markhor_appkit::draw_section_header(ctx, dx as f64, y as f64, dw as f64, "Scenes", m, t);
        y += 30;
        if self.home.scenes.is_empty() {
            markhor_render::draw_text_multiline(ctx, dx as f64, y as f64, dw as f64,
                &m.font_family, m.font_size, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                "No scenes yet. Set your accessories how you like them,\nthen capture that state as a scene below.", 4, false);
            y += 52;
        }
        let cols: i32 = if dw >= 620 { 3 } else { 2 };
        let gap = 14;
        let card_w = (dw - gap * (cols - 1)) / cols;
        let card_h = 104;
        let scenes = self.home.scenes.clone();
        for (i, scene) in scenes.iter().enumerate() {
            let x = dx + (i as i32 % cols) * (card_w + gap);
            let cy = y + (i as i32 / cols) * (card_h + gap);
            markhor_appkit::draw_card(ctx, x as f64, cy as f64, card_w as f64, card_h as f64, m, t);
            ui::draw_icon(ctx, Icon::Play, (x + 14) as f64, (cy + 14) as f64, 22.0,
                t.colors.c(&t.colors.accent));
            markhor_render::draw_text_box_vcenter(ctx, (x + 44) as f64, (cy + 10) as f64,
                (card_w - 84) as f64, 26.0, &m.font_family, m.font_size,
                markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &scene.name, false);
            ui::icon_button(ctx, &mut self.hits, x + card_w - 38, cy + 8, Icon::Trash,
                &format!("scene-delete:{}", scene.id), false, false, hovered, m, t);
            let summary = scene.actions.iter()
                .filter_map(|a| self.home.accessory(&a.accessory)
                    .map(|acc| format!("{} {}", acc.name, if a.on { "on" } else { "off" })))
                .take(4).collect::<Vec<_>>().join(" · ");
            markhor_render::draw_text_multiline(ctx, (x + 14) as f64, (cy + 46) as f64,
                (card_w - 28) as f64, &m.font_family, m.small_font_size,
                markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary),
                &summary, 3, false);
            self.hits.push(x + 8, cy + 40, card_w - 16, card_h - 48,
                &format!("scene:{}", scene.id));
        }
        let rows = (scenes.len() as i32 + cols - 1) / cols;
        y += rows * (card_h + gap) + 10;
        markhor_appkit::draw_section_header(ctx, dx as f64, y as f64, dw as f64,
            "Capture current state", m, t);
        y += 26;
        markhor_appkit::text_field(ctx, &mut self.hits, dx, y, 300.min(dw - 50),
            &self.scene_name, self.scene_c, self.focus == Focus::SceneName,
            "Scene name, e.g. Evening", "field:scene", m, t);
        ui::icon_button(ctx, &mut self.hits, dx + 300.min(dw - 50) + 8, y, Icon::Plus,
            "capture-scene", false, false, hovered, m, t);
    }

    fn rule_description(&self, r: &Rule) -> String {
        let acc_name = |id: &str| self.home.accessory(id)
            .map(|a| a.name.clone()).unwrap_or_else(|| "—".into());
        let action = if !r.scene.is_empty() {
            format!("apply scene “{}”", self.home.scenes.iter()
                .find(|s| s.id == r.scene).map(|s| s.name.clone())
                .unwrap_or_else(|| "—".into()))
        } else {
            format!("turn {} {}", acc_name(&r.target_accessory),
                    if r.target_on { "on" } else { "off" })
        };
        if r.kind == "time" {
            format!("At {} daily, {}", r.time, action)
        } else {
            format!("When {} turns {}, {}", acc_name(&r.trigger_accessory),
                    if r.trigger_on { "on" } else { "off" }, action)
        }
    }

    fn draw_automations(&mut self, ctx: &cairo::Context, dx: i32, top: i32, dw: i32, h: i32,
                        m: &markhor_theme::Metrics, t: &markhor_theme::Theme, hovered: Option<&str>) {
        let mut y = top;
        markhor_appkit::draw_section_header(ctx, dx as f64, y as f64, (dw - 40) as f64, "Automations", m, t);
        ui::icon_button(ctx, &mut self.hits, dx + dw - 30, y - 6, Icon::Plus, "add-rule",
            false, false, hovered, m, t);
        y += 30;
        let rules = self.home.rules.clone();
        if rules.is_empty() {
            markhor_render::draw_text_multiline(ctx, dx as f64, y as f64, dw as f64,
                &m.font_family, m.font_size, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                "No automations yet. Click + for a time-of-day or\naccessory-triggered rule.", 4, false);
            y += 52;
        }
        for r in &rules {
            if y > h - 300 {
                break;
            }
            let selected = self.selected_rule.as_deref() == Some(r.id.as_str());
            if selected {
                let (fill, _) = t.colors.accent_pair();
                markhor_render::fill_rounded(ctx, (dx - 6) as f64, y as f64, (dw + 12) as f64,
                    50.0, m.selection_radius, fill.with_alpha(0.18));
            }
            ui::draw_icon(ctx, if r.kind == "time" { Icon::Clock } else { Icon::Sensor },
                dx as f64, (y + 13) as f64, 22.0, t.colors.c(&t.colors.text_secondary));
            markhor_render::draw_text_box_vcenter(ctx, (dx + 32) as f64, (y + 3) as f64,
                (dw - 150) as f64, 22.0, &m.font_family, m.font_size,
                markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &r.name, false);
            markhor_render::draw_text_box_vcenter(ctx, (dx + 32) as f64, (y + 25) as f64,
                (dw - 150) as f64, 20.0, &m.font_family, m.small_font_size,
                markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary),
                &self.rule_description(r), false);
            markhor_appkit::draw_switch(ctx, (dx + dw - 92) as f64, (y + 13) as f64,
                if r.enabled { 1.0 } else { 0.0 },
                markhor_appkit::ControlState::default(), m, t);
            self.hits.push(dx + dw - 96, y + 9, 52, 32, &format!("rule-toggle:{}", r.id));
            ui::icon_button(ctx, &mut self.hits, dx + dw - 36, y + 10, Icon::Trash,
                &format!("rule-delete:{}", r.id), false, false, hovered, m, t);
            self.hits.push(dx, y, dw - 110, 50, &format!("rule:{}", r.id));
            y += 56;
        }
        // Editor for the selected rule.
        if let Some(rule) = self.selected_rule.clone()
            .and_then(|id| self.home.rules.iter().find(|r| r.id == id).cloned())
        {
            y += 8;
            markhor_appkit::draw_separator_inset(ctx, dx as f64, y as f64, dw as f64, 0.0, t);
            y += 14;
            markhor_appkit::draw_section_header(ctx, dx as f64, y as f64, dw as f64,
                "Edit automation", m, t);
            ui::icon_button(ctx, &mut self.hits, dx + dw - 30, y - 6, Icon::Check, "save-rule",
                false, false, hovered, m, t);
            y += 28;
            let col_w = (dw - 20) / 2;
            // Name + time fields.
            markhor_appkit::draw_form_label_top(ctx, dx as f64, y as f64, col_w as f64, "Name", m, t);
            markhor_appkit::text_field(ctx, &mut self.hits, dx, y + 20, col_w,
                &self.rule_form[0].clone(), self.rule_c[0],
                self.focus == Focus::RuleForm(0), "Automation name", "field:rule:0", m, t);
            markhor_appkit::draw_form_label_top(ctx, (dx + col_w + 20) as f64, y as f64,
                col_w as f64, "Time (HH:MM, for time rules)", m, t);
            markhor_appkit::text_field(ctx, &mut self.hits, dx + col_w + 20, y + 20, col_w,
                &self.rule_form[1].clone(), self.rule_c[1],
                self.focus == Focus::RuleForm(1), "19:00", "field:rule:1", m, t);
            y += 20 + m.field_height + 14;
            // Cycle buttons: kind / trigger / scene / target.
            let acc_name = |id: &str| self.home.accessory(id)
                .map(|a| a.name.clone()).unwrap_or_else(|| "—".into());
            let scene_name = if rule.scene.is_empty() {
                "One accessory".to_string()
            } else {
                format!("Scene: {}", self.home.scenes.iter()
                    .find(|s| s.id == rule.scene).map(|s| s.name.clone())
                    .unwrap_or_else(|| "—".into()))
            };
            let buttons: [(String, &str); 6] = [
                (format!("Trigger: {}", if rule.kind == "time" { "Time" } else { "Accessory" }), "rule-cycle:kind"),
                (format!("When: {}", acc_name(&rule.trigger_accessory)), "rule-cycle:trigger"),
                (format!("Turns {}", if rule.trigger_on { "on" } else { "off" }), "rule-cycle:trigger-on"),
                (scene_name, "rule-cycle:scene"),
                (format!("Target: {}", acc_name(&rule.target_accessory)), "rule-cycle:target"),
                (format!("Set {}", if rule.target_on { "on" } else { "off" }), "rule-cycle:target-on"),
            ];
            for (i, (label, action)) in buttons.iter().enumerate() {
                let bx = dx + (i % 3) as i32 * ((dw - 20) / 3 + 10);
                let by = y + (i / 3) as i32 * (m.button_height + 10);
                let bw = (dw - 20) / 3;
                markhor_appkit::button(ctx, &mut self.hits, bx, by, bw, label, false, action, m, t);
            }
        }
    }

    fn field_row(&mut self, ctx: &cairo::Context, x: i32, y: i32, w: i32, idx: usize,
                 label: &str, placeholder: &str,
                 m: &markhor_theme::Metrics, t: &markhor_theme::Theme) -> i32 {
        markhor_appkit::draw_form_label_top(ctx, x as f64, y as f64, w as f64, label, m, t);
        let fy = y + 20;
        let text = self.form[idx].clone();
        markhor_appkit::text_field(ctx, &mut self.hits, x, fy, w, &text, self.form_c[idx],
            self.focus == Focus::Form(idx), placeholder,
            &format!("field:form:{}", idx), m, t);
        fy + m.field_height + 12
    }

    fn draw_accessory(&mut self, ctx: &cairo::Context, dx: i32, top: i32, dw: i32,
                      m: &markhor_theme::Metrics, t: &markhor_theme::Theme, hovered: Option<&str>) {
        if self.selected.is_none() {
            markhor_render::draw_text_multiline(ctx, dx as f64, (top + 40) as f64, dw as f64,
                &m.font_family, m.font_size, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                "Select an accessory tile on the Dashboard, or click + to add one.", 4, true);
            return;
        }
        let title = if self.form[0].is_empty() { "Accessory" } else { &self.form[0] };
        markhor_appkit::heading_box(ctx, dx, top, dw - 150, m, t, title);
        let mut bx = dx + dw - 30;
        ui::icon_button(ctx, &mut self.hits, bx, top, Icon::Trash, "delete",
            self.confirm_delete, false, hovered, m, t);
        bx -= 36;
        ui::icon_button(ctx, &mut self.hits, bx, top, Icon::Sensor, "test",
            false, false, hovered, m, t);
        bx -= 36;
        ui::icon_button(ctx, &mut self.hits, bx, top, Icon::Play, "drive",
            false, false, hovered, m, t);
        bx -= 36;
        ui::icon_button(ctx, &mut self.hits, bx, top, Icon::Check, "save",
            false, false, hovered, m, t);
        let mut y = top + 48;
        let col_w = (dw - 20) / 2;
        let y1 = self.field_row(ctx, dx, y, col_w, 0, "Name", "Ceiling Light", m, t);
        let y2 = self.field_row(ctx, dx + col_w + 20, y, col_w, 1, "Room", "Living Room", m, t);
        y = y1.max(y2);
        // Kind cycler + state.
        markhor_appkit::draw_form_label_top(ctx, dx as f64, y as f64, col_w as f64, "Type", m, t);
        let bw = markhor_appkit::button_width(ctx, &self.form[6], m).max(120);
        markhor_appkit::button(ctx, &mut self.hits, dx, y + 20, bw, &self.form[6].clone(),
            false, "kind", m, t);
        if let Some(acc) = self.selected.clone()
            .and_then(|id| self.home.accessory(&id).cloned())
        {
            let state = if acc.on { "On" } else { "Off" };
            markhor_render::draw_text_box_vcenter(ctx, (dx + col_w + 20) as f64, (y + 20) as f64,
                col_w as f64, m.button_height as f64, &m.font_family, m.font_size,
                markhor_render::Weight::Normal, t.colors.c(&t.colors.text),
                &format!("State: {} {}", state, acc.value_label()), false);
        }
        y += 20 + m.button_height + 14;
        y = self.field_row(ctx, dx, y, dw, 2, "HTTP endpoint template ({state} {value} {name})",
            "http://192.168.1.50/relay?state={state}", m, t);
        let y1 = self.field_row(ctx, dx, y, col_w, 3, "Shell command — on",
            "curl -s http://…/on", m, t);
        let y2 = self.field_row(ctx, dx + col_w + 20, y, col_w, 4, "Shell command — off",
            "curl -s http://…/off", m, t);
        y = y1.max(y2);
        y = self.field_row(ctx, dx, y, dw, 5, "Status command (prints on/off or a number)",
            "curl -s http://…/status", m, t);
        markhor_render::draw_text_multiline(ctx, dx as f64, y as f64, dw as f64,
            &m.font_family, m.small_font_size, markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary),
            "▶ sends the current state through the endpoint/command; the sensor icon tests \
             status read-back. With neither set, this accessory is local-state-only — \
             nothing leaves this machine. Commands run via sh with a 6s timeout; \
             the state file is stored 0600 but not encrypted.", 4, false);
    }
}

fn next_in(options: &[String], current: &str) -> String {
    if options.is_empty() {
        return String::new();
    }
    let i = options.iter().position(|o| o == current).map(|i| i + 1).unwrap_or(0);
    options[i % options.len()].clone()
}

fn kind_icon(kind: &str) -> Icon {
    match kind {
        "Light" => Icon::Bulb,
        "Switch" => Icon::Switch,
        "Sensor" => Icon::Sensor,
        "Thermostat" => Icon::Thermometer,
        "Lock" => Icon::Lock,
        "Fan" => Icon::Fan,
        _ => Icon::Home,
    }
}

fn demo_home() -> Home {
    let mk = |name: &str, room: &str, kind: &str, on: bool, value: f64| Accessory {
        id: model::new_id(),
        name: name.into(),
        room: room.into(),
        kind: kind.into(),
        on,
        value,
        ..Default::default()
    };
    let accessories = vec![
        mk("Ceiling Light", "Living Room", "Light", true, 80.0),
        mk("Floor Lamp", "Living Room", "Light", false, 40.0),
        mk("Thermostat", "Living Room", "Thermostat", true, 21.0),
        mk("Kitchen Light", "Kitchen", "Light", true, 100.0),
        mk("Kettle Plug", "Kitchen", "Switch", false, 0.0),
        mk("Bedroom Lamp", "Bedroom", "Light", false, 30.0),
        mk("Front Door", "Hall", "Lock", true, 0.0),
        mk("Hall Sensor", "Hall", "Sensor", true, 19.5),
        mk("Ceiling Fan", "Bedroom", "Fan", false, 50.0),
    ];
    let id_of = |name: &str| accessories.iter().find(|a| a.name == name)
        .map(|a| a.id.clone()).unwrap_or_default();
    let scene = |name: &str, acts: &[(&str, bool, f64)]| Scene {
        id: model::new_id(),
        name: name.into(),
        actions: acts.iter().map(|(n, on, v)| SceneAction {
            accessory: id_of(n), on: *on, value: *v,
        }).collect(),
    };
    let scenes = vec![
        scene("Evening", &[("Ceiling Light", true, 50.0), ("Floor Lamp", true, 60.0),
                           ("Kitchen Light", false, 100.0)]),
        scene("Movie", &[("Ceiling Light", false, 80.0), ("Floor Lamp", true, 20.0)]),
        scene("Good Morning", &[("Ceiling Light", true, 100.0), ("Kitchen Light", true, 100.0),
                                ("Bedroom Lamp", true, 70.0), ("Kettle Plug", true, 0.0)]),
    ];
    let rules = vec![
        Rule {
            id: model::new_id(), name: "Evening lights".into(), kind: "time".into(),
            time: "19:00".into(), scene: scenes[0].id.clone(),
            trigger_accessory: id_of("Front Door"),
            target_accessory: id_of("Ceiling Light"), ..Default::default()
        },
        Rule {
            id: model::new_id(), name: "Door unlocks hall".into(), kind: "trigger".into(),
            trigger_accessory: id_of("Front Door"), trigger_on: false,
            target_accessory: id_of("Ceiling Light"), target_on: true,
            ..Default::default()
        },
    ];
    Home {
        rooms: vec!["Living Room".into(), "Kitchen".into(), "Bedroom".into(), "Hall".into()],
        accessories,
        scenes,
        rules,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("Usage: markhor-home [--demo]");
        return;
    }
    let demo = args.iter().any(|a| a == "--demo")
        || std::env::var("MARKHOR_HOME_DEMO").map(|v| v == "1").unwrap_or(false);
    let path = model::data_path();
    let home = if demo {
        demo_home()
    } else {
        model::load(&path).unwrap_or_else(|| Home {
            rooms: vec!["Living Room".into(), "Kitchen".into(), "Bedroom".into()],
            ..Default::default()
        })
    };
    let (conn, win, w, h) = markhor_appkit::open_window_sized(
        "markhor-home",
        "Home",
        "MARKHOR_HOME_GEOMETRY",
        (160, 70, 1020, 680),
        markhor_appkit::WindowSize { min: (800, 540), max: None },
    );
    let (result_tx, results) = std::sync::mpsc::channel();
    let mut app = App {
        conn,
        win,
        w,
        h,
        theme: LiveTheme::new(),
        hits: Hits::default(),
        tracker: markhor_appkit::HoverTracker::new(),
        home,
        path,
        demo,
        tab: Tab::Dashboard,
        room_filter: "All".into(),
        selected: None,
        form: Default::default(),
        form_c: [0; 7],
        room_field: String::new(),
        room_c: 0,
        scene_name: String::new(),
        scene_c: 0,
        selected_rule: None,
        rule_form: Default::default(),
        rule_c: [0; 2],
        focus: Focus::None,
        scroll: 0,
        status: if demo {
            "Alex's home (demo) — accessories are local-state-only until given an endpoint/command".into()
        } else {
            String::new()
        },
        error: String::new(),
        confirm_delete: false,
        results,
        result_tx,
        last_rule_check: std::time::Instant::now(),
        dirty: true,
    };
    if let Some(first) = app.home.accessories.first().map(|a| a.id.clone()) {
        app.select(&first);
    }
    if let Some(first) = app.home.rules.first().map(|r| r.id.clone()) {
        app.select_rule(&first);
    }
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("File".into(), vec![("New Accessory".into(), "add-accessory".into())]),
        ("View".into(), vec![
            ("Dashboard".into(), "tab:dashboard".into()),
            ("Scenes".into(), "tab:scenes".into()),
            ("Automations".into(), "tab:automations".into()),
        ]),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    println!("HOME_READY demo={} accessories={} scenes={} rules={}",
             demo, app.home.accessories.len(), app.home.scenes.len(), app.home.rules.len());
    markhor_core::log("markhor-home", "HOME_READY");
    app.draw();
    loop {
        if app.theme.poll() {
            app.dirty = true;
        }
        while let Ok(msg) = app.results.try_recv() {
            app.status = msg;
            app.dirty = true;
        }
        if app.last_rule_check.elapsed() >= std::time::Duration::from_secs(20) {
            app.last_rule_check = std::time::Instant::now();
            app.check_time_rules();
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
                    if e.detail == 4 || e.detail == 5 {
                        if e.detail == 4 {
                            app.scroll = app.scroll.saturating_sub(1);
                        } else {
                            app.scroll += 1;
                        }
                        app.dirty = true;
                    } else if e.detail == 1 {
                        if let Some(action) = app.hits.at(e.event_x as i32, e.event_y as i32) {
                            app.act(&action);
                        } else {
                            app.focus = Focus::None;
                            app.dirty = true;
                        }
                    }
                }
                Event::KeyPress(e) => {
                    if let Some(fk) = app.tracker.focus_key(&app.hits, e.detail, u16::from(e.state)) {
                        match fk {
                            markhor_appkit::FocusKey::Moved(a, _kind) => app.act(&a),
                            markhor_appkit::FocusKey::Activate(a) => app.act(&a),
                        }
                        app.dirty = true;
                    } else if let Some(key) = markhor_appkit::decode_key(e.detail, u16::from(e.state)) {
                        match key {
                            Key::Enter => {
                                match app.focus {
                                    Focus::RoomField => app.act("add-room"),
                                    Focus::SceneName => app.act("capture-scene"),
                                    Focus::Form(_) => app.save_form(),
                                    Focus::RuleForm(_) => app.save_rule_form(),
                                    Focus::None => {}
                                }
                                app.dirty = true;
                            }
                            Key::Escape => {
                                app.focus = Focus::None;
                                app.confirm_delete = false;
                                app.dirty = true;
                            }
                            _ => {
                                match app.focus {
                                    Focus::RoomField => {
                                        markhor_appkit::edit_line(&mut app.room_field, &mut app.room_c, &key);
                                    }
                                    Focus::SceneName => {
                                        markhor_appkit::edit_line(&mut app.scene_name, &mut app.scene_c, &key);
                                    }
                                    Focus::Form(i) if i < 7 => {
                                        markhor_appkit::edit_line(&mut app.form[i], &mut app.form_c[i], &key);
                                    }
                                    Focus::RuleForm(i) if i < 2 => {
                                        markhor_appkit::edit_line(&mut app.rule_form[i], &mut app.rule_c[i], &key);
                                    }
                                    _ => {}
                                }
                                app.dirty = true;
                            }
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
    fn demo_home_is_complete() {
        let home = demo_home();
        assert_eq!(home.rooms.len(), 4);
        assert!(home.accessories.len() >= 8);
        assert!(home.scenes.len() >= 3);
        assert_eq!(home.rules.len(), 2);
        // Every scene action points at a real accessory.
        for s in &home.scenes {
            for a in &s.actions {
                assert!(home.accessory(&a.accessory).is_some());
            }
        }
        // Demo accessories have no control route: honest
        // local-state-only, nothing phoned home.
        assert!(home.accessories.iter().all(|a| !a.has_control()));
    }

    #[test]
    fn next_in_cycles() {
        let opts = vec!["a".to_string(), "b".to_string(), String::new()];
        assert_eq!(next_in(&opts, "a"), "b");
        assert_eq!(next_in(&opts, ""), "a");
        assert_eq!(next_in(&[], "a"), "");
    }
}
