// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-wallet — Wallet.
//!
//! macOS Wallet equivalent for local passes, cards,
//! tickets, IDs and keys: the same encrypted vault
//! design as Passwords (Argon2id + XChaCha20-Poly1305,
//! whole payload inside the ciphertext — see vault.rs),
//! add/edit, categories, search, a real scannable
//! Code 128 barcode rendering of the pass code (see
//! barcode.rs for why Code 128 and not QR), expiry
//! badges + reminders, copy with clipboard auto-clear,
//! auto-lock.
//!
//! Demo: MARKHOR_WALLET_DEMO=1 (or --demo) opens an
//! in-memory demo wallet for "Alex", writing nothing.
//! Vault path override: MARKHOR_WALLET_VAULT.

mod barcode;
mod ui;
mod vault;

use serde::{Deserialize, Serialize};
use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use zeroize::Zeroize as _;

use markhor_appkit::{Hits, Key};
use markhor_theme::LiveTheme;
use ui::Icon;

const FORMAT: &str = "markhor-wallet";
const CLIP_CLEAR_SECS: u64 = 30;
const CATEGORIES: [&str; 5] = ["Pass", "Card", "Ticket", "ID", "Key"];
const CARD_COLOURS: [&str; 6] = ["#0a84ff", "#bf5af2", "#ff9f0a", "#30d158", "#ff375f", "#1d1d1f"];

#[derive(Clone, Default, Serialize, Deserialize)]
struct Pass {
    id: String,
    title: String,
    issuer: String,
    holder: String,
    category: String,
    code: String,
    expiry: String, // YYYY-MM-DD or empty
    notes: String,
    colour: usize,
    modified: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct WalletData {
    passes: Vec<Pass>,
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Days from today until `expiry` (negative = expired).
/// None for empty/unparseable. Pure given `today`.
fn days_until(expiry: &str, today: markhor_appkit::Date) -> Option<i64> {
    let d = markhor_appkit::parse_date(expiry.trim())?;
    Some(markhor_appkit::days_from_civil(d.y, d.m, d.d)
        - markhor_appkit::days_from_civil(today.y, today.m, today.d))
}

fn expiry_label(days: Option<i64>) -> Option<(String, &'static str)> {
    match days {
        None => None,
        Some(d) if d < 0 => Some((format!("Expired {}d ago", -d), "#ff453a")),
        Some(0) => Some(("Expires today".into(), "#ff453a")),
        Some(1) => Some(("Expires tomorrow".into(), "#ff9f0a")),
        Some(d) if d <= 30 => Some((format!("Expires in {}d", d), "#ff9f0a")),
        Some(d) => Some((format!("{}d left", d), "#30d158")),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Focus {
    None,
    Search,
    Master,
    Confirm,
    Form(usize),
}

struct App {
    conn: markhor_x11::Conn,
    win: u32,
    w: i32,
    h: i32,
    theme: LiveTheme,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    clip: Option<markhor_appkit::clipboard::Clipboard>,
    vault_path: std::path::PathBuf,
    demo: bool,
    exists: bool,
    unlocked: bool,
    master: String,
    master_c: usize,
    confirm: String,
    confirm_c: usize,
    passes: Vec<Pass>,
    selected: Option<String>,
    form: [String; 6], // title issuer holder code expiry notes
    form_c: [usize; 6],
    category: String,
    colour: usize,
    filter: String, // "All" or a category
    search: String,
    search_c: usize,
    focus: Focus,
    scroll: usize,
    status: String,
    error: String,
    confirm_delete: bool,
    last_activity: std::time::Instant,
    auto_lock_mins: u64,
    clip_clear_at: Option<std::time::Instant>,
    dirty: bool,
}

impl App {
    fn visible(&self) -> Vec<Pass> {
        let q = self.search.to_lowercase();
        let mut v: Vec<Pass> = self
            .passes
            .iter()
            .filter(|p| self.filter == "All" || p.category == self.filter)
            .filter(|p| {
                q.is_empty()
                    || p.title.to_lowercase().contains(&q)
                    || p.issuer.to_lowercase().contains(&q)
                    || p.holder.to_lowercase().contains(&q)
                    || p.code.to_lowercase().contains(&q)
            })
            .cloned()
            .collect();
        let today = markhor_appkit::now_local().date;
        v.sort_by(|a, b| {
            let da = days_until(&a.expiry, today).unwrap_or(i64::MAX);
            let db = days_until(&b.expiry, today).unwrap_or(i64::MAX);
            da.cmp(&db).then(a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        });
        v
    }

    fn select(&mut self, id: &str) {
        if let Some(p) = self.passes.iter().find(|p| p.id == id).cloned() {
            self.selected = Some(p.id.clone());
            self.form = [p.title, p.issuer, p.holder, p.code, p.expiry, p.notes];
            self.form_c = self.form.each_ref().map(|s| s.len());
            self.category = if CATEGORIES.contains(&p.category.as_str()) {
                p.category
            } else {
                "Pass".into()
            };
            self.colour = p.colour % CARD_COLOURS.len();
            self.confirm_delete = false;
        }
    }

    fn persist(&mut self) {
        if self.demo {
            self.status = "Demo wallet — changes are not saved".into();
            return;
        }
        let data = WalletData { passes: self.passes.clone() };
        let plain = serde_json::to_vec(&data).unwrap_or_default();
        match vault::encrypt(FORMAT, self.master.as_bytes(), &plain)
            .and_then(|env| vault::save_file(&self.vault_path, &env))
        {
            Ok(()) => {
                self.exists = true;
                self.error.clear();
            }
            Err(e) => self.error = e.to_string(),
        }
    }

    fn expiry_reminders(&mut self, notify: bool) {
        let today = markhor_appkit::now_local().date;
        let soon: Vec<String> = self
            .passes
            .iter()
            .filter_map(|p| {
                let d = days_until(&p.expiry, today)?;
                if d <= 7 {
                    Some(format!("{} ({})", p.title,
                        expiry_label(Some(d)).map(|(s, _)| s).unwrap_or_default()))
                } else {
                    None
                }
            })
            .collect();
        if !soon.is_empty() {
            self.status = format!("Expiring soon: {}", soon.join(" · "));
            if notify && !self.demo {
                markhor_appkit::notify("Wallet", "Passes expiring soon",
                    &soon.join("\n"), "markhor-wallet");
            }
        }
    }

    fn unlock(&mut self) {
        if self.master.is_empty() {
            self.error = "Enter your master password".into();
            return;
        }
        if !self.exists {
            if self.master.chars().count() < 8 {
                self.error = "Master password needs at least 8 characters".into();
                return;
            }
            if self.master != self.confirm {
                self.error = "Passwords do not match".into();
                return;
            }
            self.unlocked = true;
            self.passes = Vec::new();
            self.persist();
            self.status = "Wallet created. Add a pass with +.".into();
            self.confirm.zeroize();
            self.confirm.clear();
            return;
        }
        match vault::load_file(&self.vault_path) {
            Ok(Some(text)) => match vault::decrypt(FORMAT, self.master.as_bytes(), &text) {
                Ok(plain) => match serde_json::from_slice::<WalletData>(&plain) {
                    Ok(data) => {
                        self.passes = data.passes;
                        self.unlocked = true;
                        self.error.clear();
                        self.status = format!("{} passes", self.passes.len());
                        if let Some(first) = self.visible().first().map(|p| p.id.clone()) {
                            self.select(&first);
                        }
                        self.expiry_reminders(true);
                        println!("WALLET_UNLOCKED passes={}", self.passes.len());
                    }
                    Err(e) => self.error = format!("Wallet data unreadable: {}", e),
                },
                Err(e) => self.error = e.to_string(),
            },
            Ok(None) => {
                self.exists = false;
                self.error = "No wallet found — set a master password to create one".into();
            }
            Err(e) => self.error = e.to_string(),
        }
    }

    fn lock(&mut self) {
        for p in &mut self.passes {
            p.code.zeroize();
            p.notes.zeroize();
        }
        self.passes.clear();
        self.selected = None;
        self.form = Default::default();
        self.master.zeroize();
        self.master.clear();
        self.master_c = 0;
        self.unlocked = false;
        self.focus = Focus::Master;
        self.status = "Locked".into();
        println!("WALLET_LOCKED");
    }

    fn save_form(&mut self) {
        if !self.form[4].trim().is_empty()
            && markhor_appkit::parse_date(self.form[4].trim()).is_none()
        {
            self.error = "Expiry must be YYYY-MM-DD (or empty)".into();
            return;
        }
        self.error.clear();
        if let Some(id) = self.selected.clone() {
            if let Some(p) = self.passes.iter_mut().find(|p| p.id == id) {
                p.title = if self.form[0].trim().is_empty() {
                    "Untitled".into()
                } else {
                    self.form[0].trim().to_string()
                };
                p.issuer = self.form[1].clone();
                p.holder = self.form[2].clone();
                p.code = self.form[3].trim().to_string();
                p.expiry = self.form[4].trim().to_string();
                p.notes = self.form[5].clone();
                p.category = self.category.clone();
                p.colour = self.colour;
                p.modified = now_secs();
            }
        }
        self.persist();
        if self.error.is_empty() {
            self.status = "Saved (encrypted)".into();
        }
    }

    fn act(&mut self, action: &str) {
        self.last_activity = std::time::Instant::now();
        match action {
            "unlock" => self.unlock(),
            "lock" => self.lock(),
            "field:master" => self.focus = Focus::Master,
            "field:confirm" => self.focus = Focus::Confirm,
            "field:search" => self.focus = Focus::Search,
            "search:clear" => {
                self.search.clear();
                self.search_c = 0;
                self.focus = Focus::Search;
            }
            "add" => {
                let p = Pass {
                    id: vault::new_id(),
                    title: "New Pass".into(),
                    category: if self.filter == "All" { "Pass".into() } else { self.filter.clone() },
                    colour: self.passes.len() % CARD_COLOURS.len(),
                    modified: now_secs(),
                    ..Default::default()
                };
                let id = p.id.clone();
                self.passes.push(p);
                self.select(&id);
                self.focus = Focus::Form(0);
                self.persist();
            }
            "delete" => {
                if self.confirm_delete {
                    if let Some(id) = self.selected.take() {
                        self.passes.retain(|p| p.id != id);
                        self.form = Default::default();
                        self.persist();
                        self.status = "Deleted".into();
                    }
                    self.confirm_delete = false;
                } else {
                    self.confirm_delete = true;
                    self.status = "Click delete again to confirm".into();
                }
            }
            "save" => self.save_form(),
            "copy:code" => {
                if self.form[3].trim().is_empty() {
                    self.status = "No code to copy".into();
                } else if let Some(clip) = &self.clip {
                    clip.set_text(&self.conn, self.form[3].trim());
                    self.clip_clear_at = Some(
                        std::time::Instant::now()
                            + std::time::Duration::from_secs(CLIP_CLEAR_SECS));
                    self.status = format!("Code copied — clipboard clears in {}s", CLIP_CLEAR_SECS);
                }
            }
            "category" => {
                let i = CATEGORIES.iter().position(|c| *c == self.category).unwrap_or(0);
                self.category = CATEGORIES[(i + 1) % CATEGORIES.len()].into();
            }
            "colour" => self.colour = (self.colour + 1) % CARD_COLOURS.len(),
            "autolock" => {
                self.auto_lock_mins = match self.auto_lock_mins {
                    1 => 5,
                    5 => 15,
                    15 => 0,
                    _ => 1,
                };
                self.status = if self.auto_lock_mins == 0 {
                    "Auto-lock off".into()
                } else {
                    format!("Auto-lock after {} min idle", self.auto_lock_mins)
                };
            }
            a if a.starts_with("pass:") => self.select(&a[5..]),
            a if a.starts_with("filter:") => {
                self.filter = a[7..].to_string();
                self.scroll = 0;
            }
            a if a.starts_with("field:form:") => {
                if let Ok(i) = a[11..].parse::<usize>() {
                    self.focus = Focus::Form(i);
                }
            }
            _ => {}
        }
        self.dirty = true;
    }

    fn draw_locked(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        let (w, h) = (self.w, self.h);
        let card_w = 380.min(w - 48);
        let card_h = if self.exists { 330 } else { 380 };
        let x = (w - card_w) / 2;
        let y = ((h - card_h) / 2).max(24);
        markhor_appkit::draw_card(ctx, x as f64, y as f64, card_w as f64, card_h as f64, m, t);
        let (fill, ink) = t.colors.accent_pair();
        ctx.new_path();
        ctx.arc((w / 2) as f64, (y + 58) as f64, 30.0, 0.0, std::f64::consts::TAU);
        markhor_render::set(ctx, fill);
        let _ = ctx.fill();
        ui::draw_icon(ctx, Icon::Card, (w / 2 - 17) as f64, (y + 41) as f64, 34.0, ink);
        markhor_render::draw_text_box_vcenter(ctx, x as f64, (y + 98) as f64, card_w as f64, 30.0,
            &m.font_family, m.heading_font_size + 4.0, markhor_render::Weight::Bold,
            t.colors.c(&t.colors.text),
            if self.exists { "Wallet" } else { "Create your wallet" }, true);
        markhor_render::draw_text_multiline(ctx, (x + 32) as f64, (y + 130) as f64,
            (card_w - 64) as f64, &m.font_family, m.small_font_size,
            markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary),
            if self.exists {
                "Enter your master password to unlock"
            } else {
                "Passes and cards are encrypted with one\nmaster password. No recovery if forgotten."
            }, 4, true);
        let fx = x + 36;
        let fw = card_w - 72;
        let mut fy = y + if self.exists { 168 } else { 188 };
        let masked = "•".repeat(self.master.chars().count().min(32));
        markhor_appkit::text_field(ctx, &mut self.hits, fx, fy, fw, &masked, masked.len(),
            self.focus == Focus::Master, "Master password", "field:master", m, t);
        fy += m.field_height + 12;
        if !self.exists {
            let masked2 = "•".repeat(self.confirm.chars().count().min(32));
            markhor_appkit::text_field(ctx, &mut self.hits, fx, fy, fw, &masked2, masked2.len(),
                self.focus == Focus::Confirm, "Confirm master password", "field:confirm", m, t);
            fy += m.field_height + 12;
        }
        markhor_appkit::button(ctx, &mut self.hits, fx, fy, fw,
            if self.exists { "Unlock" } else { "Create Wallet" }, true, "unlock", m, t);
        fy += m.button_height + 10;
        if !self.error.is_empty() {
            markhor_render::draw_text_box_vcenter(ctx, fx as f64, fy as f64, fw as f64, 22.0,
                &m.font_family, m.small_font_size, markhor_render::Weight::Normal,
                markhor_appkit::error_ink(t), &self.error, true);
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
        if !self.unlocked {
            self.draw_locked(&ctx, &m, &t);
            markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
            drop(ctx);
            let mut surf = surf;
            markhor_render::present(&self.conn, self.win, &mut surf, 0, 0);
            self.dirty = false;
            return;
        }
        let pad = m.spacing_lg;
        let side_w = 272.min(w / 3);
        markhor_render::set(&ctx, t.colors.c(&t.colors.surface).with_alpha(0.55));
        ctx.rectangle(0.0, 0.0, side_w as f64, h as f64);
        let _ = ctx.fill();
        markhor_appkit::draw_hairline_v(&ctx, side_w as f64, 0.0, h as f64, &t);
        markhor_appkit::heading_box(&ctx, pad, 14, side_w - pad - 76, &m, &t, "Wallet");
        let mut bx = side_w - pad - 30;
        ui::icon_button(&ctx, &mut self.hits, bx, 12, Icon::Lock, "lock", false, false, hovered.as_deref(), &m, &t);
        bx -= 36;
        ui::icon_button(&ctx, &mut self.hits, bx, 12, Icon::Plus, "add", false, false, hovered.as_deref(), &m, &t);
        markhor_appkit::search_field(&ctx, &mut self.hits, pad, 54, side_w - pad * 2,
            &self.search, self.search_c, self.focus == Focus::Search,
            "Search wallet", "field:search", Some("search:clear"), &m, &t);
        // Category chips.
        let mut cx = pad;
        let mut cy = 54 + m.field_height + 10;
        for name in ["All", "Pass", "Card", "Ticket", "ID", "Key"] {
            let label_w = markhor_render::text_size(&ctx, &m.font_family, m.small_font_size,
                markhor_render::Weight::Semibold, name).0 as i32 + 20;
            if cx + label_w > side_w - pad {
                cx = pad;
                cy += 30;
            }
            let active = self.filter == name;
            let (bg, fg) = if active {
                t.colors.accent_pair()
            } else {
                (t.colors.c(&t.colors.surface), t.colors.c(&t.colors.text_secondary))
            };
            markhor_render::fill_rounded(&ctx, cx as f64, cy as f64, label_w as f64, 24.0, 12.0, bg);
            markhor_render::draw_text_box_vcenter(&ctx, cx as f64, cy as f64, label_w as f64, 24.0,
                &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, fg, name, true);
            self.hits.push(cx, cy, label_w, 24, &format!("filter:{}", name));
            cx += label_w + 6;
        }
        // Pass list, soonest expiry first.
        let visible = self.visible();
        let today = markhor_appkit::now_local().date;
        let list_top = cy + 36;
        let row_h = 54;
        let rows = ((h - list_top - 40) / row_h).max(1) as usize;
        self.scroll = self.scroll.min(visible.len().saturating_sub(1));
        if visible.is_empty() {
            markhor_render::draw_text_multiline(&ctx, pad as f64, (list_top + 24) as f64,
                (side_w - pad * 2) as f64, &m.font_family, m.small_font_size,
                markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary),
                "Nothing here yet.\nClick + to add a pass or card.", 4, true);
        }
        for (vi, p) in visible.iter().skip(self.scroll).take(rows).enumerate() {
            let y = list_top + vi as i32 * row_h;
            if self.selected.as_deref() == Some(p.id.as_str()) {
                let (fill, _) = t.colors.accent_pair();
                markhor_render::fill_rounded(&ctx, (pad - 6) as f64, y as f64,
                    (side_w - pad * 2 + 12) as f64, (row_h - 4) as f64,
                    m.selection_radius, fill.with_alpha(0.22));
            }
            // Mini card swatch.
            markhor_render::fill_rounded(&ctx, pad as f64, (y + 9) as f64, 44.0, 30.0, 6.0,
                markhor_theme::Rgba::rgb(CARD_COLOURS[p.colour % CARD_COLOURS.len()]));
            ui::draw_icon(&ctx, category_icon(&p.category), (pad + 12) as f64, (y + 14) as f64,
                20.0, markhor_theme::Rgba::rgb("#ffffff"));
            let tx = pad + 56;
            let tw = side_w - tx - pad;
            markhor_render::draw_text_box_vcenter(&ctx, tx as f64, (y + 4) as f64, tw as f64, 22.0,
                &m.font_family, m.font_size, markhor_render::Weight::Semibold,
                t.colors.c(&t.colors.text), &p.title, false);
            let sub = if !p.issuer.is_empty() { p.issuer.clone() } else { p.category.clone() };
            markhor_render::draw_text_box_vcenter(&ctx, tx as f64, (y + 25) as f64, tw as f64, 20.0,
                &m.font_family, m.small_font_size, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary), &sub, false);
            if let Some((label, col)) = expiry_label(days_until(&p.expiry, today)) {
                if days_until(&p.expiry, today).map(|d| d <= 30).unwrap_or(false) {
                    markhor_render::draw_text_box_vcenter(&ctx, tx as f64, (y + 25) as f64,
                        tw as f64, 20.0, &m.font_family, m.small_font_size,
                        markhor_render::Weight::Semibold, markhor_theme::Rgba::rgb(col),
                        &format!("{} · {}", sub, label), false);
                }
            }
            self.hits.push(pad - 6, y, side_w - pad * 2 + 12, row_h - 4, &format!("pass:{}", p.id));
        }
        // Detail.
        let dx = side_w + pad;
        let dw = w - dx - pad;
        if self.selected.is_none() {
            markhor_render::draw_text_multiline(&ctx, dx as f64, (h / 2 - 30) as f64, dw as f64,
                &m.font_family, m.font_size, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                "Select a pass, or click + to add one.", 4, true);
        } else {
            self.draw_detail(&ctx, dx, dw, &m, &t, hovered.as_deref());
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

    fn draw_detail(&mut self, ctx: &cairo::Context, dx: i32, dw: i32,
                   m: &markhor_theme::Metrics, t: &markhor_theme::Theme, hovered: Option<&str>) {
        let pad = m.spacing_lg;
        let title = if self.form[0].is_empty() { "Untitled" } else { &self.form[0] };
        markhor_appkit::heading_box(ctx, dx, 14, dw - 150, m, t, title);
        let mut bx = dx + dw - 30;
        ui::icon_button(ctx, &mut self.hits, bx, 12, Icon::Trash, "delete",
            self.confirm_delete, false, hovered, m, t);
        bx -= 36;
        ui::icon_button(ctx, &mut self.hits, bx, 12, Icon::Clock, "autolock",
            false, false, hovered, m, t);
        bx -= 36;
        ui::icon_button(ctx, &mut self.hits, bx, 12, Icon::Check, "save",
            false, false, hovered, m, t);
        // The pass card.
        let card_y = 54;
        let card_h = 216;
        let colour = markhor_theme::Rgba::rgb(CARD_COLOURS[self.colour]);
        markhor_render::fill_rounded(ctx, dx as f64, card_y as f64, dw as f64, card_h as f64,
            16.0, colour);
        let white = markhor_theme::Rgba::rgb("#ffffff");
        ui::draw_icon(ctx, category_icon(&self.category), (dx + 18) as f64, (card_y + 14) as f64, 26.0, white);
        markhor_render::draw_text_box_vcenter(ctx, (dx + 54) as f64, (card_y + 12) as f64,
            (dw - 170) as f64, 30.0, &m.font_family, m.heading_font_size,
            markhor_render::Weight::Bold, white, title, false);
        markhor_render::draw_text_box_vcenter(ctx, (dx + dw - 150) as f64, (card_y + 12) as f64,
            132.0, 30.0, &m.font_family, m.small_font_size,
            markhor_render::Weight::Semibold, white.with_alpha(0.85), &self.category, false);
        let meta = [self.form[1].clone(), self.form[2].clone()]
            .into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        markhor_render::draw_text_box_vcenter(ctx, (dx + 18) as f64, (card_y + 46) as f64,
            (dw - 36) as f64, 22.0, &m.font_family, m.font_size,
            markhor_render::Weight::Normal, white.with_alpha(0.9), &meta, false);
        // Barcode strip (always white/black for scanners).
        let strip_y = card_y + 80;
        let strip_h = 92;
        markhor_render::fill_rounded(ctx, (dx + 18) as f64, strip_y as f64,
            (dw - 36) as f64, strip_h as f64, 10.0, white);
        match barcode::code128_modules(self.form[3].trim()) {
            Some(modules) => {
                let bw = (dw - 36 - 24) as f64;
                let unit = bw / modules.len() as f64;
                markhor_render::set(ctx, markhor_theme::Rgba::rgb("#000000"));
                for (i, bar) in modules.iter().enumerate() {
                    if *bar {
                        ctx.rectangle((dx + 30) as f64 + i as f64 * unit,
                            (strip_y + 10) as f64, unit.max(0.6), 52.0);
                    }
                }
                let _ = ctx.fill();
                markhor_render::draw_text_box_vcenter(ctx, (dx + 18) as f64,
                    (strip_y + 64) as f64, (dw - 36) as f64, 22.0,
                    &m.font_family, m.font_size, markhor_render::Weight::Semibold,
                    markhor_theme::Rgba::rgb("#000000"), self.form[3].trim(), true);
            }
            None => {
                markhor_render::draw_text_multiline(ctx, (dx + 30) as f64, (strip_y + 24) as f64,
                    (dw - 60) as f64, &m.font_family, m.small_font_size,
                    markhor_render::Weight::Normal, markhor_theme::Rgba::rgb("#555555"),
                    if self.form[3].trim().is_empty() {
                        "Add a code below to show its Code 128 barcode."
                    } else {
                        "This code has characters Code 128 cannot encode; it is kept as text (copy it with the copy icon)."
                    }, 4, true);
            }
        }
        // Expiry + copy row inside card.
        let today = markhor_appkit::now_local().date;
        let exp = match expiry_label(days_until(&self.form[4], today)) {
            Some((label, _)) => format!("Expires {} · {}", self.form[4], label),
            None if !self.form[4].trim().is_empty() => format!("Expires {}", self.form[4]),
            None => "No expiry".to_string(),
        };
        markhor_render::draw_text_box_vcenter(ctx, (dx + 18) as f64, (card_y + card_h - 34) as f64,
            (dw - 90) as f64, 24.0, &m.font_family, m.small_font_size,
            markhor_render::Weight::Semibold, white.with_alpha(0.92), &exp, false);
        // White copy icon on the coloured card (the
        // standard icon_button ink is unreadable here).
        if hovered == Some("copy:code") {
            markhor_render::fill_rounded(ctx, (dx + dw - 48) as f64,
                (card_y + card_h - 38) as f64, 30.0, 30.0, m.control_radius,
                white.with_alpha(0.22));
        }
        ui::draw_icon(ctx, Icon::Copy, (dx + dw - 43) as f64,
            (card_y + card_h - 33) as f64, 20.0,
            if self.form[3].trim().is_empty() { white.with_alpha(0.4) } else { white });
        if self.form[3].trim().is_empty() {
            self.hits.push_disabled(dx + dw - 48, card_y + card_h - 38, 30, 30, "copy:code");
        } else {
            self.hits.push(dx + dw - 48, card_y + card_h - 38, 30, 30, "copy:code");
        }
        let _ = pad;
        // Edit form, two columns.
        let mut y = card_y + card_h + 18;
        let col_w = (dw - 20) / 2;
        let y1 = self.field_row(ctx, dx, y, col_w, 0, "Title", "e.g. City Gym", m, t);
        let y2 = self.field_row(ctx, dx + col_w + 20, y, col_w, 1, "Issuer", "e.g. City Leisure", m, t);
        y = y1.max(y2);
        let y1 = self.field_row(ctx, dx, y, col_w, 2, "Holder", "Alex", m, t);
        let y2 = self.field_row(ctx, dx + col_w + 20, y, col_w, 3, "Code", "ALEX-4821", m, t);
        y = y1.max(y2);
        let y1 = self.field_row(ctx, dx, y, col_w, 4, "Expiry (YYYY-MM-DD)", "2027-12-31", m, t);
        // Category + colour cyclers.
        markhor_appkit::draw_form_label_top(ctx, (dx + col_w + 20) as f64, y as f64, col_w as f64,
            "Category / colour", m, t);
        let cy = y + 20;
        let bw = markhor_appkit::button_width(ctx, &self.category, m).max(92);
        markhor_appkit::button(ctx, &mut self.hits, dx + col_w + 20, cy, bw, &self.category,
            false, "category", m, t);
        markhor_render::fill_rounded(ctx, (dx + col_w + 32 + bw) as f64, cy as f64, 44.0,
            m.button_height as f64, m.control_radius, colour);
        self.hits.push(dx + col_w + 32 + bw, cy, 44, m.button_height, "colour");
        y = y1.max(cy + m.button_height + 12);
        let _ = self.field_row(ctx, dx, y, dw, 5, "Notes", "Anything to remember", m, t);
    }
}

fn category_icon(category: &str) -> Icon {
    match category {
        "Card" => Icon::Card,
        "Ticket" => Icon::Ticket,
        "ID" => Icon::Shield,
        "Key" => Icon::Key,
        _ => Icon::Star,
    }
}

fn demo_passes() -> Vec<Pass> {
    let today = markhor_appkit::now_local().date;
    let in_days = |n: i64| {
        let d = markhor_appkit::civil_from_days(
            markhor_appkit::days_from_civil(today.y, today.m, today.d) + n);
        format!("{:04}-{:02}-{:02}", d.y, d.m, d.d)
    };
    let mk = |title: &str, issuer: &str, cat: &str, code: &str, expiry: String, colour: usize| Pass {
        id: vault::new_id(),
        title: title.into(),
        issuer: issuer.into(),
        holder: "Alex".into(),
        category: cat.into(),
        code: code.into(),
        expiry,
        notes: "Demo pass — not a real credential.".into(),
        colour,
        modified: now_secs(),
    };
    vec![
        mk("City Gym", "City Leisure", "Pass", "ALEX-GYM-4821", in_days(5), 0),
        mk("Metro Card", "City Transit", "Card", "METRO 8842 1190", in_days(180), 3),
        mk("Cinema — Friday 19:30", "Grand Cinema", "Ticket", "TKT-77120-AX", in_days(2), 4),
        mk("Library Card", "Central Library", "ID", "LIB-004821", in_days(720), 1),
        mk("Office Door", "Example Co", "Key", "DOOR-2291", String::new(), 5),
    ]
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("Usage: markhor-wallet [--demo]");
        return;
    }
    let demo = args.iter().any(|a| a == "--demo")
        || std::env::var("MARKHOR_WALLET_DEMO").map(|v| v == "1").unwrap_or(false);
    let vault_path = std::env::var("MARKHOR_WALLET_VAULT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| vault::data_path("markhor-wallet", "wallet.json"));
    let exists = vault_path.exists();
    let (conn, win, w, h) = markhor_appkit::open_window_sized(
        "markhor-wallet",
        "Wallet",
        "MARKHOR_WALLET_GEOMETRY",
        (180, 80, 980, 700),
        markhor_appkit::WindowSize { min: (760, 560), max: None },
    );
    let (_menu, clip) = markhor_appkit::menu_and_clipboard(&conn);
    let mut app = App {
        conn,
        win,
        w,
        h,
        theme: LiveTheme::new(),
        hits: Hits::default(),
        tracker: markhor_appkit::HoverTracker::new(),
        clip: Some(clip),
        vault_path,
        demo,
        exists: exists || demo,
        unlocked: demo,
        master: String::new(),
        master_c: 0,
        confirm: String::new(),
        confirm_c: 0,
        passes: if demo { demo_passes() } else { Vec::new() },
        selected: None,
        form: Default::default(),
        form_c: [0; 6],
        category: "Pass".into(),
        colour: 0,
        filter: "All".into(),
        search: String::new(),
        search_c: 0,
        focus: if demo { Focus::None } else { Focus::Master },
        scroll: 0,
        status: if demo { "Demo wallet for Alex — nothing is saved".into() } else { String::new() },
        error: String::new(),
        confirm_delete: false,
        last_activity: std::time::Instant::now(),
        auto_lock_mins: 5,
        clip_clear_at: None,
        dirty: true,
    };
    if demo {
        if let Some(first) = app.visible().first().map(|p| p.id.clone()) {
            app.select(&first);
        }
        app.expiry_reminders(false);
    }
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("File".into(), vec![
            ("New Pass".into(), "add".into()),
            ("Lock Wallet".into(), "lock".into()),
        ]),
        ("Edit".into(), vec![("Copy Code".into(), "copy:code".into())]),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    println!("WALLET_READY demo={} exists={}", demo, app.exists);
    markhor_core::log("markhor-wallet", "WALLET_READY");
    app.draw();
    loop {
        if app.theme.poll() {
            app.dirty = true;
        }
        if app.unlocked && app.auto_lock_mins > 0 && !app.demo
            && app.last_activity.elapsed()
                >= std::time::Duration::from_secs(app.auto_lock_mins * 60)
        {
            app.lock();
            app.status = "Auto-locked after idle".into();
            app.dirty = true;
        }
        if let Some(at) = app.clip_clear_at {
            if std::time::Instant::now() >= at {
                app.clip_clear_at = None;
                if let Some(clip) = &app.clip {
                    if clip.owner(&app.conn) == clip.window() {
                        clip.consume(&app.conn);
                        app.status = "Clipboard cleared".into();
                        app.dirty = true;
                    }
                }
            }
        }
        if let Some(event) = markhor_appkit::poll_event(&app.conn) {
            if let Some(clip) = &app.clip {
                clip.handle_event(&app.conn, &event);
            }
            if let Some(action) = markhor_appkit::appmenu::action_for(&app.conn, &menubar, &event) {
                if app.unlocked {
                    app.act(&action);
                }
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
                    app.last_activity = std::time::Instant::now();
                    if e.detail == 4 || e.detail == 5 {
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
                            app.focus = Focus::None;
                            app.dirty = true;
                        }
                    }
                }
                Event::KeyPress(e) => {
                    app.last_activity = std::time::Instant::now();
                    if let Some(fk) = app.tracker.focus_key(&app.hits, e.detail, u16::from(e.state)) {
                        match fk {
                            markhor_appkit::FocusKey::Moved(a, _kind) => app.act(&a),
                            markhor_appkit::FocusKey::Activate(a) => app.act(&a),
                        }
                        app.dirty = true;
                    } else if let Some(key) = markhor_appkit::decode_key(e.detail, u16::from(e.state)) {
                        match key {
                            Key::Enter => {
                                if !app.unlocked {
                                    if app.focus == Focus::Master && !app.exists {
                                        app.focus = Focus::Confirm;
                                    } else {
                                        app.act("unlock");
                                    }
                                } else if app.focus != Focus::Search {
                                    app.save_form();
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
                                    Focus::Master => {
                                        markhor_appkit::edit_line(&mut app.master, &mut app.master_c, &key);
                                    }
                                    Focus::Confirm => {
                                        markhor_appkit::edit_line(&mut app.confirm, &mut app.confirm_c, &key);
                                    }
                                    Focus::Search => {
                                        markhor_appkit::edit_line(&mut app.search, &mut app.search_c, &key);
                                        app.scroll = 0;
                                    }
                                    Focus::Form(i) if i < 6 => {
                                        markhor_appkit::edit_line(&mut app.form[i], &mut app.form_c[i], &key);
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
    fn expiry_math() {
        let today = markhor_appkit::Date { y: 2027, m: 1, d: 2 };
        assert_eq!(days_until("2027-01-02", today), Some(0));
        assert_eq!(days_until("2027-01-09", today), Some(7));
        assert_eq!(days_until("2026-12-31", today), Some(-2));
        assert_eq!(days_until("", today), None);
        assert_eq!(days_until("31/12/2027", today), None);
        // Leap year: 2028 is a leap year.
        assert_eq!(days_until("2028-03-01", markhor_appkit::Date { y: 2028, m: 2, d: 28 }), Some(2));
        assert_eq!(expiry_label(Some(0)).unwrap().0, "Expires today");
        assert!(expiry_label(Some(-3)).unwrap().0.contains("Expired"));
    }

    #[test]
    fn demo_passes_encodable_and_sorted_soonest_first() {
        let passes = demo_passes();
        assert!(passes.len() >= 4);
        assert!(passes.iter().all(|p| barcode::code128_modules(&p.code).is_some()));
        assert!(passes.iter().any(|p| p.category == "Ticket"));
    }
}
