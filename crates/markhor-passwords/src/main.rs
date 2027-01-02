// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-passwords — Passwords.
//!
//! macOS Passwords equivalent: an encrypted vault
//! (Argon2id + XChaCha20-Poly1305, whole payload inside
//! the ciphertext — see vault.rs for the design and its
//! honest limits), unlock/lock with auto-lock, entries
//! (site / username / password / notes / TOTP secret),
//! live TOTP codes, a CSPRNG password generator, a
//! strength meter, search, copy with a 30-second
//! clipboard clear, and encrypted import/export.
//!
//! Demo: MARKHOR_PASSWORDS_DEMO=1 (or --demo) opens an
//! in-memory demo vault for "Alex", unlocked, writing
//! nothing to disk. Vault path override:
//! MARKHOR_PASSWORDS_VAULT.

mod totp;
mod ui;
mod vault;

use serde::{Deserialize, Serialize};
use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use zeroize::Zeroize as _;

use markhor_appkit::{Hits, Key};
use markhor_theme::LiveTheme;
use ui::Icon;

const FORMAT: &str = "markhor-passwords";
const CLIP_CLEAR_SECS: u64 = 30;

#[derive(Clone, Default, Serialize, Deserialize)]
struct Entry {
    id: String,
    title: String,
    site: String,
    username: String,
    password: String,
    notes: String,
    totp_secret: String,
    favourite: bool,
    modified: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct VaultData {
    entries: Vec<Entry>,
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Password strength: estimated entropy bits from the
/// character classes present, minus penalties for
/// repeats, sequences and a small common-password list.
/// Pure; returns (bits, label 0..=4).
fn strength(pw: &str) -> (f64, usize) {
    if pw.is_empty() {
        return (0.0, 0);
    }
    let mut pool = 0.0f64;
    if pw.chars().any(|c| c.is_ascii_lowercase()) { pool += 26.0; }
    if pw.chars().any(|c| c.is_ascii_uppercase()) { pool += 26.0; }
    if pw.chars().any(|c| c.is_ascii_digit()) { pool += 10.0; }
    if pw.chars().any(|c| !c.is_ascii_alphanumeric()) { pool += 33.0; }
    let mut bits = pw.chars().count() as f64 * pool.max(2.0).log2();
    let lower = pw.to_lowercase();
    const COMMON: &[&str] = &["password", "123456", "qwerty", "letmein", "admin",
        "welcome", "monkey", "dragon", "iloveyou", "sunshine", "princess", "football"];
    if COMMON.iter().any(|c| lower.contains(c)) {
        bits = bits.min(18.0);
    }
    // Repeated characters and runs (abc / 321) add little.
    let chars: Vec<char> = pw.chars().collect();
    let mut penalty = 0.0;
    for w in chars.windows(2) {
        if w[0] == w[1] { penalty += 2.0; }
        if (w[1] as i32 - w[0] as i32).abs() == 1 { penalty += 1.0; }
    }
    bits = (bits - penalty).max(4.0);
    let level = match bits {
        b if b < 28.0 => 0,
        b if b < 45.0 => 1,
        b if b < 65.0 => 2,
        b if b < 90.0 => 3,
        _ => 4,
    };
    (bits, level)
}

const STRENGTH_LABELS: [&str; 5] = ["Very weak", "Weak", "Fair", "Strong", "Excellent"];

/// CSPRNG password with at least one char per enabled
/// class. Rejection sampling — no modulo bias.
fn generate(len: usize, upper: bool, lower: bool, digits: bool, symbols: bool) -> String {
    let mut classes: Vec<&[u8]> = Vec::new();
    if lower { classes.push(b"abcdefghjkmnpqrstuvwxyz"); }
    if upper { classes.push(b"ABCDEFGHJKMNPQRSTUVWXYZ"); }
    if digits { classes.push(b"23456789"); }
    if symbols { classes.push(b"!@#$%^&*()-_=+[]{};:,.?"); }
    if classes.is_empty() {
        classes.push(b"abcdefghjkmnpqrstuvwxyz");
    }
    let pick = |set: &[u8]| -> char {
        let limit = 256 - (256 % set.len());
        loop {
            let b = vault::random_bytes(1)[0] as usize;
            if b < limit {
                return set[b % set.len()] as char;
            }
        }
    };
    let all: Vec<u8> = classes.iter().flat_map(|c| c.iter().copied()).collect();
    let mut out: Vec<char> = classes.iter().map(|c| pick(c)).collect();
    while out.len() < len.max(classes.len()) {
        out.push(pick(&all));
    }
    // Fisher–Yates with the CSPRNG so the guaranteed
    // class chars are not predictably at the front.
    for i in (1..out.len()).rev() {
        let j = (vault::random_bytes(2)[0] as usize * 256
            + vault::random_bytes(1)[0] as usize) % (i + 1);
        out.swap(i, j);
    }
    out.into_iter().collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Focus {
    None,
    Search,
    Master,
    Confirm,
    Form(usize),
    Path,
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Details,
    Generator,
    Vault,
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
    entries: Vec<Entry>,
    selected: Option<String>,
    form: [String; 6], // title site username password notes totp
    form_c: [usize; 6],
    reveal: bool,
    search: String,
    search_c: usize,
    focus: Focus,
    tab: Tab,
    scroll: usize,
    status: String,
    error: String,
    confirm_delete: bool,
    gen_len: usize,
    gen: [bool; 4], // upper lower digits symbols
    generated: String,
    path_field: String,
    path_c: usize,
    last_activity: std::time::Instant,
    auto_lock_mins: u64, // 0 = never
    clip_clear_at: Option<std::time::Instant>,
    clip_value: String,
    last_second: u64,
    dirty: bool,
}

impl App {
    fn visible(&self) -> Vec<Entry> {
        let q = self.search.to_lowercase();
        let mut v: Vec<Entry> = self
            .entries
            .iter()
            .filter(|e| {
                q.is_empty()
                    || e.title.to_lowercase().contains(&q)
                    || e.site.to_lowercase().contains(&q)
                    || e.username.to_lowercase().contains(&q)
            })
            .cloned()
            .collect();
        v.sort_by(|a, b| {
            b.favourite
                .cmp(&a.favourite)
                .then(a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        });
        v
    }

    fn select(&mut self, id: &str) {
        if let Some(e) = self.entries.iter().find(|e| e.id == id).cloned() {
            self.selected = Some(e.id.clone());
            self.form = [e.title, e.site, e.username, e.password, e.notes, e.totp_secret];
            self.form_c = self.form.each_ref().map(|s| s.len());
            self.reveal = false;
            self.confirm_delete = false;
        }
    }

    fn persist(&mut self) {
        if self.demo {
            self.status = "Demo vault — changes are not saved".into();
            return;
        }
        let data = VaultData { entries: self.entries.clone() };
        let plain = serde_json::to_vec(&data).unwrap_or_default();
        match vault::encrypt(FORMAT, self.master.as_bytes(), &plain)
            .and_then(|env| vault::save_file(&self.vault_path, &env))
        {
            Ok(()) => {
                self.exists = true;
                self.status = "Vault saved (encrypted)".into();
                self.error.clear();
            }
            Err(e) => self.error = e.to_string(),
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
            self.entries = Vec::new();
            self.persist();
            self.status = "Vault created. Add your first password with +.".into();
            self.confirm.zeroize();
            self.confirm.clear();
            return;
        }
        match vault::load_file(&self.vault_path) {
            Ok(Some(text)) => match vault::decrypt(FORMAT, self.master.as_bytes(), &text) {
                Ok(plain) => match serde_json::from_slice::<VaultData>(&plain) {
                    Ok(data) => {
                        self.entries = data.entries;
                        self.unlocked = true;
                        self.error.clear();
                        self.status = format!("{} passwords", self.entries.len());
                        if let Some(first) = self.visible().first().map(|e| e.id.clone()) {
                            self.select(&first);
                        }
                        println!("PASSWORDS_UNLOCKED entries={}", self.entries.len());
                    }
                    Err(e) => self.error = format!("Vault data unreadable: {}", e),
                },
                Err(e) => self.error = e.to_string(),
            },
            Ok(None) => {
                self.exists = false;
                self.error = "No vault found — set a master password to create one".into();
            }
            Err(e) => self.error = e.to_string(),
        }
    }

    fn lock(&mut self) {
        for e in &mut self.entries {
            e.password.zeroize();
            e.totp_secret.zeroize();
            e.notes.zeroize();
        }
        self.entries.clear();
        self.selected = None;
        self.form = Default::default();
        self.generated.zeroize();
        self.generated.clear();
        self.master.zeroize();
        self.master.clear();
        self.master_c = 0;
        self.unlocked = false;
        self.focus = Focus::Master;
        self.status = "Locked".into();
        println!("PASSWORDS_LOCKED");
    }

    fn copy(&mut self, text: &str, what: &str) {
        if text.is_empty() {
            self.status = format!("Nothing to copy for {}", what);
            return;
        }
        if let Some(clip) = &self.clip {
            clip.set_text(&self.conn, text);
            self.clip_value = text.to_string();
            self.clip_clear_at =
                Some(std::time::Instant::now() + std::time::Duration::from_secs(CLIP_CLEAR_SECS));
            self.status = format!(
                "{} copied — clipboard clears in {}s",
                what, CLIP_CLEAR_SECS
            );
        } else {
            self.error = "Clipboard unavailable".into();
        }
    }

    fn save_form(&mut self) {
        let title = if self.form[0].trim().is_empty() {
            "Untitled".to_string()
        } else {
            self.form[0].trim().to_string()
        };
        if let Some(id) = self.selected.clone() {
            if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
                e.title = title;
                e.site = self.form[1].trim().to_string();
                e.username = self.form[2].clone();
                e.password = self.form[3].clone();
                e.notes = self.form[4].clone();
                e.totp_secret = self.form[5].trim().to_string();
                e.modified = now_secs();
            }
        }
        self.persist();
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
            "field:path" => self.focus = Focus::Path,
            "add" => {
                let e = Entry {
                    id: vault::new_id(),
                    title: "New Password".into(),
                    modified: now_secs(),
                    ..Default::default()
                };
                let id = e.id.clone();
                self.entries.push(e);
                self.select(&id);
                self.tab = Tab::Details;
                self.focus = Focus::Form(0);
                self.persist();
            }
            "delete" => {
                if self.confirm_delete {
                    if let Some(id) = self.selected.take() {
                        self.entries.retain(|e| e.id != id);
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
            "reveal" => self.reveal = !self.reveal,
            "favourite" => {
                if let Some(id) = self.selected.clone() {
                    if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
                        e.favourite = !e.favourite;
                    }
                    self.persist();
                }
            }
            "copy:user" => {
                let v = self.form[2].clone();
                self.copy(&v, "Username");
            }
            "copy:pass" => {
                let v = self.form[3].clone();
                self.copy(&v, "Password");
            }
            "copy:totp" => {
                if let Some((code, _)) = totp::totp_now(&self.form[5], now_secs()) {
                    self.copy(&code, "Verification code");
                } else {
                    self.status = "Add a valid TOTP secret first".into();
                }
            }
            "copy:gen" => {
                let v = self.generated.clone();
                self.copy(&v, "Generated password");
            }
            "tab:details" => self.tab = Tab::Details,
            "tab:gen" => {
                self.tab = Tab::Generator;
                if self.generated.is_empty() {
                    self.generated = generate(self.gen_len, self.gen[0], self.gen[1], self.gen[2], self.gen[3]);
                }
            }
            "tab:vault" => self.tab = Tab::Vault,
            "gen:new" => {
                self.generated = generate(self.gen_len, self.gen[0], self.gen[1], self.gen[2], self.gen[3]);
            }
            "gen:use" => {
                if self.selected.is_some() && !self.generated.is_empty() {
                    self.form[3] = self.generated.clone();
                    self.form_c[3] = self.form[3].len();
                    self.tab = Tab::Details;
                    self.save_form();
                    self.status = "Generated password saved to this entry".into();
                } else {
                    self.status = "Select an entry first".into();
                }
            }
            "gen:len-" => {
                self.gen_len = self.gen_len.saturating_sub(1).max(8);
                self.generated = generate(self.gen_len, self.gen[0], self.gen[1], self.gen[2], self.gen[3]);
            }
            "gen:len+" => {
                self.gen_len = (self.gen_len + 1).min(64);
                self.generated = generate(self.gen_len, self.gen[0], self.gen[1], self.gen[2], self.gen[3]);
            }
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
            "export" => {
                let path = std::path::PathBuf::from(self.path_field.trim());
                if self.path_field.trim().is_empty() {
                    self.error = "Enter an export path first".into();
                } else {
                    let data = VaultData { entries: self.entries.clone() };
                    let plain = serde_json::to_vec(&data).unwrap_or_default();
                    match vault::encrypt(FORMAT, self.master.as_bytes(), &plain)
                        .and_then(|env| vault::save_file(&path, &env))
                    {
                        Ok(()) => {
                            self.error.clear();
                            self.status = format!(
                                "Encrypted export written to {} (same master password)",
                                path.display()
                            );
                        }
                        Err(e) => self.error = e.to_string(),
                    }
                }
            }
            "import" => {
                let path = std::path::PathBuf::from(self.path_field.trim());
                match vault::load_file(&path) {
                    Ok(Some(text)) => {
                        match vault::decrypt(FORMAT, self.master.as_bytes(), &text)
                            .and_then(|plain| {
                                serde_json::from_slice::<VaultData>(&plain)
                                    .map_err(|e| vault::VaultError::Corrupt(e.to_string()))
                            }) {
                            Ok(data) => {
                                let mut added = 0;
                                for e in data.entries {
                                    let dup = self.entries.iter().any(|x| {
                                        x.title == e.title && x.username == e.username
                                    });
                                    if !dup {
                                        self.entries.push(e);
                                        added += 1;
                                    }
                                }
                                self.persist();
                                self.status = format!("Imported {} entries (duplicates skipped)", added);
                            }
                            Err(e) => {
                                self.error = format!(
                                    "{} — import needs the export's master password",
                                    e
                                )
                            }
                        }
                    }
                    Ok(None) => self.error = "No file at that path".into(),
                    Err(e) => self.error = e.to_string(),
                }
            }
            a if a.starts_with("entry:") => self.select(&a[6..]),
            a if a.starts_with("field:form:") => {
                if let Ok(i) = a[11..].parse::<usize>() {
                    self.focus = Focus::Form(i);
                }
            }
            a if a.starts_with("gen:class:") => {
                if let Ok(i) = a[10..].parse::<usize>() {
                    if i < 4 {
                        // Keep at least one class enabled.
                        if self.gen[i] && self.gen.iter().filter(|g| **g).count() == 1 {
                            self.status = "At least one character class must stay on".into();
                        } else {
                            self.gen[i] = !self.gen[i];
                            self.generated = generate(
                                self.gen_len, self.gen[0], self.gen[1], self.gen[2], self.gen[3],
                            );
                        }
                    }
                }
            }
            _ => {}
        }
        self.dirty = true;
    }

    fn draw_locked(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        let (w, h) = (self.w, self.h);
        let card_w = 380.min(w - 48);
        let card_h = if self.exists { 330 } else { 372 };
        let x = (w - card_w) / 2;
        let y = ((h - card_h) / 2).max(24);
        markhor_appkit::draw_card(ctx, x as f64, y as f64, card_w as f64, card_h as f64, m, t);
        // Key disc.
        let (fill, ink) = t.colors.accent_pair();
        ctx.new_path();
        ctx.arc((w / 2) as f64, (y + 58) as f64, 30.0, 0.0, std::f64::consts::TAU);
        markhor_render::set(ctx, fill);
        let _ = ctx.fill();
        ui::draw_icon(ctx, Icon::Key, (w / 2 - 17) as f64, (y + 41) as f64, 34.0, ink);
        let title = if self.exists { "Passwords" } else { "Create your vault" };
        markhor_render::draw_text_box_vcenter(ctx, x as f64, (y + 98) as f64, card_w as f64, 30.0,
            &m.font_family, m.heading_font_size + 4.0, markhor_render::Weight::Bold,
            t.colors.c(&t.colors.text), title, true);
        let sub = if self.exists {
            "Enter your master password to unlock"
        } else {
            "One master password encrypts every entry.\nThere is no recovery if you forget it."
        };
        markhor_render::draw_text_multiline(ctx, (x + 32) as f64, (y + 130) as f64,
            (card_w - 64) as f64, &m.font_family, m.small_font_size,
            markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), sub, 4, true);
        let fx = x + 36;
        let fw = card_w - 72;
        let mut fy = y + if self.exists { 168 } else { 188 };
        let masked = "•".repeat(self.master.chars().count().min(32));
        markhor_appkit::text_field(ctx, &mut self.hits, fx, fy, fw, &masked,
            masked.len(), self.focus == Focus::Master, "Master password",
            "field:master", m, t);
        fy += m.field_height + 12;
        if !self.exists {
            let masked2 = "•".repeat(self.confirm.chars().count().min(32));
            markhor_appkit::text_field(ctx, &mut self.hits, fx, fy, fw, &masked2,
                masked2.len(), self.focus == Focus::Confirm, "Confirm master password",
                "field:confirm", m, t);
            fy += m.field_height + 12;
            let (bits, level) = strength(&self.master);
            if !self.master.is_empty() {
                draw_strength(ctx, fx, fy, fw, bits, level, m, t);
                fy += 26;
            }
        }
        let label = if self.exists { "Unlock" } else { "Create Vault" };
        markhor_appkit::button(ctx, &mut self.hits, fx, fy, fw, label, true, "unlock", m, t);
        fy += m.button_height + 10;
        if !self.error.is_empty() {
            markhor_render::draw_text_box_vcenter(ctx, fx as f64, fy as f64, fw as f64, 22.0,
                &m.font_family, m.small_font_size, markhor_render::Weight::Normal,
                markhor_appkit::error_ink(t), &self.error, true);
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
        let side_w = 268.min(w / 3);
        // Sidebar surface.
        markhor_render::set(&ctx, t.colors.c(&t.colors.surface).with_alpha(0.55));
        ctx.rectangle(0.0, 0.0, side_w as f64, h as f64);
        let _ = ctx.fill();
        markhor_appkit::draw_hairline_v(&ctx, side_w as f64, 0.0, h as f64, &t);
        markhor_appkit::heading_box(&ctx, pad, 14, side_w - pad - 76, &m, &t, "Passwords");
        let mut bx = side_w - pad - 30;
        ui::icon_button(&ctx, &mut self.hits, bx, 12, Icon::Lock, "lock", false, false, hovered.as_deref(), &m, &t);
        bx -= 36;
        ui::icon_button(&ctx, &mut self.hits, bx, 12, Icon::Plus, "add", false, false, hovered.as_deref(), &m, &t);
        markhor_appkit::search_field(&ctx, &mut self.hits, pad, 54, side_w - pad * 2,
            &self.search, self.search_c, self.focus == Focus::Search,
            "Search passwords", "field:search", Some("search:clear"), &m, &t);
        // Entry list.
        let visible = self.visible();
        let list_top = 54 + m.field_height + 12;
        let row_h = 52;
        let rows = ((h - list_top - 40) / row_h).max(1) as usize;
        self.scroll = self.scroll.min(visible.len().saturating_sub(1));
        if visible.is_empty() {
            markhor_render::draw_text_multiline(&ctx, pad as f64, (list_top + 24) as f64,
                (side_w - pad * 2) as f64, &m.font_family, m.small_font_size,
                markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary),
                if self.search.is_empty() { "No passwords yet.\nClick + to add one." } else { "No matches." }, 4, true);
        }
        for (vi, e) in visible.iter().skip(self.scroll).take(rows).enumerate() {
            let y = list_top + vi as i32 * row_h;
            if self.selected.as_deref() == Some(e.id.as_str()) {
                let (fill, _) = t.colors.accent_pair();
                markhor_render::fill_rounded(&ctx, (pad - 6) as f64, y as f64,
                    (side_w - pad * 2 + 12) as f64, (row_h - 4) as f64,
                    m.selection_radius, fill.with_alpha(0.22));
            }
            let seed = e.title.bytes().map(|b| b as usize).sum();
            ui::initial_disc(&ctx, pad as f64, (y + 7) as f64, 34.0, &e.title, seed, &m);
            let tx = pad + 46;
            let tw = side_w - tx - pad - if e.favourite { 22 } else { 0 };
            markhor_render::draw_text_box_vcenter(&ctx, tx as f64, (y + 4) as f64, tw as f64, 22.0,
                &m.font_family, m.font_size, markhor_render::Weight::Semibold,
                t.colors.c(&t.colors.text), &e.title, false);
            let sub = if !e.username.is_empty() { &e.username } else { &e.site };
            markhor_render::draw_text_box_vcenter(&ctx, tx as f64, (y + 25) as f64, tw as f64, 20.0,
                &m.font_family, m.small_font_size, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary), sub, false);
            if e.favourite {
                ui::draw_icon(&ctx, Icon::Star, (side_w - pad - 18) as f64, (y + 14) as f64, 16.0,
                    markhor_theme::Rgba::rgb("#ff9f0a"));
            }
            self.hits.push(pad - 6, y, side_w - pad * 2 + 12, row_h - 4, &format!("entry:{}", e.id));
        }
        // Detail pane.
        let dx = side_w + pad;
        let dw = w - dx - pad;
        if self.selected.is_none() {
            markhor_render::draw_text_multiline(&ctx, dx as f64, (h / 2 - 30) as f64, dw as f64,
                &m.font_family, m.font_size, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                "Select a password, or click + to add one.", 4, true);
        } else {
            // Header: title + icon actions.
            let title = if self.form[0].is_empty() { "Untitled" } else { &self.form[0] };
            markhor_appkit::heading_box(&ctx, dx, 14, dw - 190, &m, &t, title);
            let fav = self.entries.iter()
                .find(|e| Some(&e.id) == self.selected.as_ref())
                .map(|e| e.favourite).unwrap_or(false);
            let mut bx = w - pad - 30;
            ui::icon_button(&ctx, &mut self.hits, bx, 12, Icon::Trash, "delete",
                self.confirm_delete, false, hovered.as_deref(), &m, &t);
            bx -= 36;
            ui::icon_button(&ctx, &mut self.hits, bx, 12, Icon::Star, "favourite",
                fav, false, hovered.as_deref(), &m, &t);
            bx -= 36;
            ui::icon_button(&ctx, &mut self.hits, bx, 12, Icon::Check, "save",
                false, false, hovered.as_deref(), &m, &t);
            // Tabs.
            let labels = ["Details", "Generator", "Vault"];
            let widths = [92, 104, 72];
            let sel = match self.tab { Tab::Details => 0, Tab::Generator => 1, Tab::Vault => 2 };
            let rects = markhor_appkit::draw_segmented(&ctx, dx, 54, 28, &widths, &labels, sel,
                m.small_font_size, None, &m, &t);
            for (i, (rx, ry, rw, rh)) in rects.iter().enumerate() {
                let act = ["tab:details", "tab:gen", "tab:vault"][i];
                self.hits.push(*rx, *ry, *rw, *rh, act);
            }
            let top = 98;
            match self.tab {
                Tab::Details => self.draw_details(&ctx, dx, top, dw, &m, &t, hovered.as_deref()),
                Tab::Generator => self.draw_generator(&ctx, dx, top, dw, &m, &t, hovered.as_deref()),
                Tab::Vault => self.draw_vault_tab(&ctx, dx, top, dw, &m, &t, hovered.as_deref()),
            }
        }
        let status = if !self.error.is_empty() { self.error.clone() } else { self.status.clone() };
        markhor_appkit::draw_status_line(&ctx, pad as f64,
            (h - markhor_appkit::STATUS_LINE_BOTTOM) as f64, (w - pad * 2) as f64,
            &status, &m, &t);
        markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
        drop(ctx);
        let mut surf = surf;
        markhor_render::present(&self.conn, self.win, &mut surf, 0, 0);
        self.dirty = false;
    }

    fn field_row(&mut self, ctx: &cairo::Context, x: i32, y: i32, w: i32, idx: usize,
                 label: &str, placeholder: &str, masked: bool,
                 m: &markhor_theme::Metrics, t: &markhor_theme::Theme) -> i32 {
        markhor_appkit::draw_form_label_top(ctx, x as f64, y as f64, w as f64, label, m, t);
        let fy = y + 20;
        let text = if masked {
            "•".repeat(self.form[idx].chars().count().min(40))
        } else {
            self.form[idx].clone()
        };
        let cursor = if masked { text.len() } else { self.form_c[idx] };
        markhor_appkit::text_field(ctx, &mut self.hits, x, fy, w, &text, cursor,
            self.focus == Focus::Form(idx), placeholder,
            &format!("field:form:{}", idx), m, t);
        fy + m.field_height + 12
    }

    fn draw_details(&mut self, ctx: &cairo::Context, dx: i32, top: i32, dw: i32,
                    m: &markhor_theme::Metrics, t: &markhor_theme::Theme, hovered: Option<&str>) {
        let col_w = (dw - 20) / 2;
        let mut y = top;
        y = self.field_row(ctx, dx, y, col_w, 0, "Title", "e.g. Example Bank", false, m, t);
        let y2 = self.field_row(ctx, dx + col_w + 20, top, col_w, 1, "Website", "example.com", false, m, t);
        y = y.max(y2);
        // Username + copy.
        let uy = self.field_row(ctx, dx, y, col_w - 40, 2, "Username", "alex@example.com", false, m, t);
        ui::icon_button(ctx, &mut self.hits, dx + col_w - 32, y + 20, Icon::Copy, "copy:user",
            false, self.form[2].is_empty(), hovered, m, t);
        // Password + reveal + copy.
        let py = self.field_row(ctx, dx + col_w + 20, y, col_w - 76, 3, "Password", "Password",
            !self.reveal, m, t);
        ui::icon_button(ctx, &mut self.hits, dx + dw - 68, y + 20,
            if self.reveal { Icon::EyeOff } else { Icon::Eye }, "reveal", self.reveal, false, hovered, m, t);
        ui::icon_button(ctx, &mut self.hits, dx + dw - 32, y + 20, Icon::Copy, "copy:pass",
            false, self.form[3].is_empty(), hovered, m, t);
        y = uy.max(py);
        let (bits, level) = strength(&self.form[3]);
        if !self.form[3].is_empty() {
            draw_strength(ctx, dx + col_w + 20, y - 6, col_w, bits, level, m, t);
        }
        y += 18;
        y = self.field_row(ctx, dx, y, dw, 4, "Notes", "Anything to remember", false, m, t);
        // TOTP.
        let ty = self.field_row(ctx, dx, y, col_w, 5, "Verification (TOTP secret)",
            "Base32 secret from the site", false, m, t);
        if let Some((code, left)) = totp::totp_now(&self.form[5], now_secs()) {
            let cx = dx + col_w + 20;
            markhor_appkit::draw_form_label_top(ctx, cx as f64, y as f64, col_w as f64, "Current code", m, t);
            let pretty = format!("{} {}", &code[..3], &code[3..]);
            markhor_render::draw_text_box_vcenter(ctx, cx as f64, (y + 18) as f64, 130.0, 34.0,
                &m.font_family, m.heading_font_size + 8.0, markhor_render::Weight::Bold,
                t.colors.c(&t.colors.text), &pretty, false);
            // Countdown bar.
            markhor_appkit::draw_progress_bar(ctx, (cx + 140) as f64, (y + 32) as f64,
                (col_w - 190).max(30) as f64, left as f64 / 30.0, t);
            ui::icon_button(ctx, &mut self.hits, dx + dw - 32, y + 20, Icon::Copy, "copy:totp",
                false, false, hovered, m, t);
        } else if !self.form[5].trim().is_empty() {
            markhor_render::draw_text_box_vcenter(ctx, (dx + col_w + 20) as f64, (y + 20) as f64,
                col_w as f64, 30.0, &m.font_family, m.small_font_size,
                markhor_render::Weight::Normal, markhor_appkit::error_ink(t),
                "That secret is not valid base32", false);
        }
        // Security summary card fills the pane usefully:
        // weak/reused counts across the whole vault.
        let cy = ty + 18;
        if cy + 92 < self.h - 44 {
            markhor_appkit::draw_card(ctx, dx as f64, cy as f64, dw as f64, 92.0, m, t);
            ui::draw_icon(ctx, Icon::Shield, (dx + 16) as f64, (cy + 14) as f64, 24.0,
                t.colors.c(&t.colors.accent));
            markhor_render::draw_text_box_vcenter(ctx, (dx + 50) as f64, (cy + 10) as f64,
                (dw - 66) as f64, 26.0, &m.font_family, m.font_size,
                markhor_render::Weight::Semibold, t.colors.c(&t.colors.text),
                "Security check", false);
            let weak = self.entries.iter().filter(|e| strength(&e.password).1 <= 1).count();
            let mut seen: Vec<&str> = Vec::new();
            let mut reused = 0;
            for e in &self.entries {
                if !e.password.is_empty() && seen.contains(&e.password.as_str()) {
                    reused += 1;
                } else {
                    seen.push(e.password.as_str());
                }
            }
            let no_totp = self.entries.iter().filter(|e| e.totp_secret.trim().is_empty()).count();
            for (i, line) in [
                format!("{} weak \u{b7} {} reused \u{b7} {} without a verification code.",
                    weak, reused, no_totp),
                format!("Auto-lock {} \u{b7} copied secrets clear from the clipboard in {}s.",
                    if self.auto_lock_mins == 0 { "off".to_string() }
                    else { format!("after {} min idle", self.auto_lock_mins) },
                    CLIP_CLEAR_SECS),
            ].iter().enumerate() {
                markhor_render::draw_text_box_vcenter(ctx, (dx + 50) as f64,
                    (cy + 38 + i as i32 * 20) as f64, (dw - 66) as f64, 20.0,
                    &m.font_family, m.small_font_size, markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary), line, false);
            }
        }
    }

    fn draw_generator(&mut self, ctx: &cairo::Context, dx: i32, top: i32, dw: i32,
                      m: &markhor_theme::Metrics, t: &markhor_theme::Theme, hovered: Option<&str>) {
        let mut y = top;
        markhor_appkit::draw_section_header(ctx, dx as f64, y as f64, dw as f64, "Password Generator", m, t);
        y += 34;
        // Generated preview card.
        markhor_appkit::draw_card(ctx, dx as f64, y as f64, dw as f64, 64.0, m, t);
        markhor_render::draw_text_box_vcenter(ctx, (dx + 18) as f64, y as f64, (dw - 130) as f64, 64.0,
            &m.font_family, m.heading_font_size + 2.0, markhor_render::Weight::Semibold,
            t.colors.c(&t.colors.text), &self.generated, false);
        ui::icon_button(ctx, &mut self.hits, dx + dw - 108, y + 17, Icon::Refresh, "gen:new",
            false, false, hovered, m, t);
        ui::icon_button(ctx, &mut self.hits, dx + dw - 72, y + 17, Icon::Copy, "copy:gen",
            false, self.generated.is_empty(), hovered, m, t);
        ui::icon_button(ctx, &mut self.hits, dx + dw - 36, y + 17, Icon::Check, "gen:use",
            false, self.selected.is_none(), hovered, m, t);
        y += 78;
        let (bits, level) = strength(&self.generated);
        draw_strength(ctx, dx, y, dw, bits, level, m, t);
        y += 40;
        // Length stepper.
        markhor_render::draw_text_box_vcenter(ctx, dx as f64, y as f64, 220.0, 30.0,
            &m.font_family, m.font_size, markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text), &format!("Length: {}", self.gen_len), false);
        ui::icon_button(ctx, &mut self.hits, dx + 150, y, Icon::Minus, "gen:len-",
            false, self.gen_len <= 8, hovered, m, t);
        ui::icon_button(ctx, &mut self.hits, dx + 188, y, Icon::Plus, "gen:len+",
            false, self.gen_len >= 64, hovered, m, t);
        y += 46;
        let names = ["Uppercase A–Z", "Lowercase a–z", "Digits 2–9", "Symbols !@#…"];
        for (i, name) in names.iter().enumerate() {
            let cx = dx + (i % 2) as i32 * ((dw - 20) / 2 + 20);
            let cy = y + (i / 2) as i32 * 44;
            markhor_render::draw_text_box_vcenter(ctx, cx as f64, cy as f64, 200.0, 30.0,
                &m.font_family, m.font_size, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text), name, false);
            markhor_appkit::draw_switch(ctx, (cx + 210) as f64, (cy + 3) as f64,
                if self.gen[i] { 1.0 } else { 0.0 },
                markhor_appkit::ControlState::default(), m, t);
            self.hits.push(cx + 210, cy, markhor_appkit::SWITCH_W, 30, &format!("gen:class:{}", i));
        }
        y += 104;
        markhor_render::draw_text_multiline(ctx, dx as f64, y as f64, dw as f64,
            &m.font_family, m.small_font_size, markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary),
            "Generated with the system CSPRNG (rejection sampling, no modulo bias). \
             Ambiguous characters (0/O, 1/l/I) are excluded. ✓ saves it to the selected entry.", 4, false);
    }

    fn draw_vault_tab(&mut self, ctx: &cairo::Context, dx: i32, top: i32, dw: i32,
                      m: &markhor_theme::Metrics, t: &markhor_theme::Theme, hovered: Option<&str>) {
        let mut y = top;
        markhor_appkit::draw_section_header(ctx, dx as f64, y as f64, dw as f64, "Vault", m, t);
        y += 36;
        let rows: [(&str, String); 3] = [
            ("Location", if self.demo { "Demo vault (in memory only)".into() }
             else { self.vault_path.display().to_string() }),
            ("Encryption", "Argon2id (32 MiB, t=3) + XChaCha20-Poly1305".into()),
            ("Entries", self.entries.len().to_string()),
        ];
        for (label, value) in rows {
            markhor_render::draw_text_box_vcenter(ctx, dx as f64, y as f64, 130.0, 26.0,
                &m.font_family, m.font_size, markhor_render::Weight::Semibold,
                t.colors.c(&t.colors.text_secondary), label, false);
            markhor_render::draw_text_box_vcenter(ctx, (dx + 140) as f64, y as f64, (dw - 140) as f64, 26.0,
                &m.font_family, m.font_size, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text), &value, false);
            y += 30;
        }
        y += 14;
        // Auto-lock cycle.
        markhor_render::draw_text_box_vcenter(ctx, dx as f64, y as f64, 300.0, 30.0,
            &m.font_family, m.font_size, markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text),
            &if self.auto_lock_mins == 0 {
                "Auto-lock: off".to_string()
            } else {
                format!("Auto-lock after {} min idle", self.auto_lock_mins)
            }, false);
        ui::icon_button(ctx, &mut self.hits, dx + 310, y, Icon::Clock, "autolock",
            false, false, hovered, m, t);
        y += 52;
        markhor_appkit::draw_section_header(ctx, dx as f64, y as f64, dw as f64, "Encrypted import / export", m, t);
        y += 34;
        markhor_appkit::draw_form_label_top(ctx, dx as f64, y as f64, dw as f64, "File path", m, t);
        y += 20;
        markhor_appkit::text_field(ctx, &mut self.hits, dx, y, dw - 84, &self.path_field,
            self.path_c, self.focus == Focus::Path,
            "~/passwords-export.json", "field:path", m, t);
        ui::icon_button(ctx, &mut self.hits, dx + dw - 76, y, Icon::Upload, "export",
            false, false, hovered, m, t);
        ui::icon_button(ctx, &mut self.hits, dx + dw - 38, y, Icon::Download, "import",
            false, false, hovered, m, t);
        y += m.field_height + 16;
        markhor_render::draw_text_multiline(ctx, dx as f64, y as f64, dw as f64,
            &m.font_family, m.small_font_size, markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary),
            "Export writes the same encrypted envelope (↑), unlocked by this master password. \
             Import (↓) merges entries, skipping duplicates. There is no plaintext export.", 4, false);
    }
}

fn draw_strength(ctx: &cairo::Context, x: i32, y: i32, w: i32, bits: f64, level: usize,
                 m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
    const COLS: [&str; 5] = ["#ff453a", "#ff9f0a", "#ffd60a", "#30d158", "#64d2ff"];
    let seg_w = ((w - 170) / 5).max(18);
    for i in 0..5 {
        let col = if i <= level {
            markhor_theme::Rgba::rgb(COLS[level])
        } else {
            t.colors.c(&t.colors.border).with_alpha(0.5)
        };
        markhor_render::fill_rounded(ctx, (x + i as i32 * (seg_w + 4)) as f64, y as f64,
            seg_w as f64, 6.0, 3.0, col);
    }
    markhor_render::draw_text_box_vcenter(ctx, (x + 5 * (seg_w + 4) + 6) as f64, (y - 7) as f64,
        160.0, 20.0, &m.font_family, m.small_font_size, markhor_render::Weight::Normal,
        t.colors.c(&t.colors.text_secondary),
        &format!("{} · ~{:.0} bits", STRENGTH_LABELS[level], bits), false);
}

fn demo_entries() -> Vec<Entry> {
    let mk = |title: &str, site: &str, user: &str, pw: &str, notes: &str, totp: &str, fav: bool| Entry {
        id: vault::new_id(),
        title: title.into(),
        site: site.into(),
        username: user.into(),
        password: pw.into(),
        notes: notes.into(),
        totp_secret: totp.into(),
        favourite: fav,
        modified: now_secs(),
    };
    vec![
        mk("Example Bank", "bank.example.com", "alex@example.com", "Tr7!qmz-K4vx#9Lp2",
           "Demo entry — not a real account.", "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ", true),
        mk("Mail", "mail.example.com", "alex@example.com", "correct-horse-battery-42",
           "", "", true),
        mk("Code Hosting", "git.example.com", "alex-dev", "Xk9$mQ2!vR8&zP5w",
           "SSH key passphrase is separate.", "JBSWY3DPEHPK3PXP", false),
        mk("Shopping", "shop.example.com", "alex@example.com", "sunny-day-2019",
           "Weak on purpose — see the strength meter.", "", false),
        mk("Home Wi-Fi", "192.168.1.1", "admin", "Purple!Tiger-88",
           "Router admin. SSID: AlexHome", "", false),
    ]
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("Usage: markhor-passwords [--demo]");
        return;
    }
    let demo = args.iter().any(|a| a == "--demo")
        || std::env::var("MARKHOR_PASSWORDS_DEMO").map(|v| v == "1").unwrap_or(false);
    let vault_path = std::env::var("MARKHOR_PASSWORDS_VAULT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| vault::data_path("markhor-passwords", "vault.json"));
    let exists = vault_path.exists();
    let (conn, win, w, h) = markhor_appkit::open_window_sized(
        "markhor-passwords",
        "Passwords",
        "MARKHOR_PASSWORDS_GEOMETRY",
        (170, 80, 980, 640),
        markhor_appkit::WindowSize { min: (760, 500), max: None },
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
        entries: if demo { demo_entries() } else { Vec::new() },
        selected: None,
        form: Default::default(),
        form_c: [0; 6],
        reveal: false,
        search: String::new(),
        search_c: 0,
        focus: if demo { Focus::None } else { Focus::Master },
        tab: Tab::Details,
        scroll: 0,
        status: if demo { "Demo vault for Alex — nothing is saved".into() } else { String::new() },
        error: String::new(),
        confirm_delete: false,
        gen_len: 20,
        gen: [true, true, true, true],
        generated: String::new(),
        path_field: String::new(),
        path_c: 0,
        last_activity: std::time::Instant::now(),
        auto_lock_mins: 5,
        clip_clear_at: None,
        clip_value: String::new(),
        last_second: now_secs(),
        dirty: true,
    };
    if demo {
        if let Some(first) = app.visible().first().map(|e| e.id.clone()) {
            app.select(&first);
        }
    }
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("File".into(), vec![
            ("New Password".into(), "add".into()),
            ("Lock Vault".into(), "lock".into()),
        ]),
        ("Edit".into(), vec![
            ("Copy Username".into(), "copy:user".into()),
            ("Copy Password".into(), "copy:pass".into()),
            ("Copy Verification Code".into(), "copy:totp".into()),
        ]),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    println!("PASSWORDS_READY demo={} exists={}", demo, app.exists);
    markhor_core::log("markhor-passwords", "PASSWORDS_READY");
    app.draw();
    loop {
        if app.theme.poll() {
            app.dirty = true;
        }
        // 1s tick: TOTP countdown + auto-lock + clip clear.
        let sec = now_secs();
        if sec != app.last_second {
            app.last_second = sec;
            if app.unlocked && !app.form[5].is_empty() {
                app.dirty = true;
            }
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
                // Clear only if the clipboard is still ours
                // and still holds what we put there.
                if let Some(clip) = &app.clip {
                    if clip.owner(&app.conn) == clip.window() {
                        clip.consume(&app.conn);
                        app.status = "Clipboard cleared".into();
                        app.dirty = true;
                    }
                }
                app.clip_value.zeroize();
                app.clip_value.clear();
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
                            markhor_appkit::FocusKey::Moved(a, _kind) => {
                                app.act(&a);
                            }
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
                                let edited = match app.focus {
                                    Focus::Master => markhor_appkit::edit_line(
                                        &mut app.master, &mut app.master_c, &key),
                                    Focus::Confirm => markhor_appkit::edit_line(
                                        &mut app.confirm, &mut app.confirm_c, &key),
                                    Focus::Search => {
                                        let r = markhor_appkit::edit_line(
                                            &mut app.search, &mut app.search_c, &key);
                                        app.scroll = 0;
                                        r
                                    }
                                    Focus::Path => markhor_appkit::edit_line(
                                        &mut app.path_field, &mut app.path_c, &key),
                                    Focus::Form(i) if i < 6 => markhor_appkit::edit_line(
                                        &mut app.form[i], &mut app.form_c[i], &key),
                                    _ => false,
                                };
                                let _ = edited;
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
    fn strength_orders_sensibly() {
        assert_eq!(strength("").1, 0);
        assert_eq!(strength("password").1, 0);
        assert_eq!(strength("12345678").1, 0);
        assert!(strength("Tr7!qmz-K4vx#9Lp2").1 >= 3);
        assert!(strength("correct-horse-battery-staple-42").0
            > strength("sunny-day-2019").0);
        // Longer beats shorter, all else equal.
        assert!(strength("aB3!xY9#mQ").0 < strength("aB3!xY9#mQ7&zP2$w").0);
    }

    #[test]
    fn generator_honours_length_and_classes() {
        for _ in 0..20 {
            let pw = generate(20, true, true, true, true);
            assert_eq!(pw.chars().count(), 20);
            assert!(pw.chars().any(|c| c.is_ascii_uppercase()));
            assert!(pw.chars().any(|c| c.is_ascii_lowercase()));
            assert!(pw.chars().any(|c| c.is_ascii_digit()));
            assert!(pw.chars().any(|c| !c.is_ascii_alphanumeric()));
            // No ambiguous glyphs.
            assert!(!pw.chars().any(|c| "0O1lI".contains(c)));
        }
        let digits = generate(12, false, false, true, false);
        assert!(digits.chars().all(|c| c.is_ascii_digit()));
        assert_ne!(generate(24, true, true, true, true),
                   generate(24, true, true, true, true));
    }

    #[test]
    fn demo_vault_has_totp_entry() {
        let entries = demo_entries();
        assert!(entries.len() >= 4);
        assert!(entries.iter().any(|e| totp::totp_now(&e.totp_secret, 59).is_some()));
    }
}
