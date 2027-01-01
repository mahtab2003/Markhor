// SPDX-License-Identifier: GPL-3.0-or-later
//! v0.0.233 (owner round 2 slice 10, audit E2.1#3/#4/#6):
//! shared mac-style sheets — alert, colour panel and the
//! CUPS print sheet. Before this, Markhor apps each hand-rolled
//! confirm dialogs, Theme Editor had the only colour
//! controls, and markhor-preview printed blind (`lp` to the
//! default queue, no dialog at all) while GTK apps showed
//! GtkPrintDialog/GtkColorChooser/GtkMessageDialog in
//! Adwaita. These are overlay cards in the open-panel
//! mould: host forwards press/key, acts on the outcome,
//! Cancel writes nothing. markhor-portal hosts the same sheets
//! in its own window for the NM/BlueZ agents and the
//! portal Print interface.

use std::path::PathBuf;

use crate::{button, button_width, edit_line, text_field, Hits, Key, Metrics, Theme};

#[derive(Debug, Clone, PartialEq)]
pub enum SheetOutcome<T> {
    Pending,
    Done(T),
    Cancelled,
}

thread_local! {
    static STANDALONE_COMP_OFF: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

/// Hosts painting a standalone sheet in its own window
/// declare compositor state so the card is translucent
/// comp-on and solid comp-off (same layout).
pub fn set_standalone_comp_off(comp_off: bool) {
    STANDALONE_COMP_OFF.with(|c| c.set(comp_off));
}

fn card_in(r: (i32, i32, i32, i32), w: i32, h: i32)
    -> (i32, i32, i32, i32) {
    let w = w.min((r.2 - 32).max(200));
    let h = h.min((r.3 - 32).max(160));
    (r.0 + (r.2 - w) / 2, r.1 + (r.3 - h) / 2, w, h)
}

fn scrim_card_in(ctx: &cairo::Context, r: (i32, i32, i32, i32),
                 c: (i32, i32, i32, i32), m: &Metrics, t: &Theme) {
    // Shared black scrim (never colors.text: near-white in
    // dark mode, the 2026-12-21 grey-slab defect).
    markhor_render::paint_scrim(ctx, r.0 as f64, r.1 as f64,
        r.2 as f64, r.3 as f64);
    crate::draw_card_fill(ctx, c.0 as f64, c.1 as f64, c.2 as f64,
        c.3 as f64,
        t.colors.c(&t.colors.surface)
            .with_alpha(m.popup_card_alpha(false)), m, t);
}

/// S12-007..010: a sheet hosted in its OWN window
/// (markhor-portal) must BE the window — it used to float
/// as a small card in a huge 860x600 grey scrim slab.
/// Standalone: card = the whole rect, surface fill, no
/// scrim. Overlay hosts keep scrim+card.
fn sheet_card(ctx: &cairo::Context, r: (i32, i32, i32, i32),
              w: i32, h: i32, standalone: bool,
              m: &Metrics, t: &Theme) -> (i32, i32, i32, i32) {
    if standalone {
        // r100fix1: translucent comp-on; the host sets
        // comp_off on the sheet for the solid fallback
        // (alpha in a comp-off ARGB window darkens).
        markhor_render::set(ctx, t.colors.c(&t.colors.surface)
            .with_alpha(m.popup_card_alpha(
                STANDALONE_COMP_OFF.with(|c| c.get()))));
        ctx.rectangle(r.0 as f64, r.1 as f64, r.2 as f64, r.3 as f64);
        let _ = ctx.fill();
        return r;
    }
    let c = card_in(r, w, h);
    scrim_card_in(ctx, r, c, m, t);
    c
}

/// Button with a visible border when inactive (sheet
/// cards are surface-coloured, so a plain surface button
/// would be invisible — print-sheet proof find).
#[allow(clippy::too_many_arguments)]
fn bordered_button(ctx: &cairo::Context, hits: &mut Hits, x: i32, y: i32,
                   w: i32, label: &str, active: bool, action: &str,
                   m: &Metrics, t: &Theme) {
    button(ctx, hits, x, y, w, label, active, action, m, t);
    if !active {
        markhor_render::stroke_rounded(ctx, x as f64, y as f64, w as f64,
            m.button_height as f64, m.control_radius,
            t.colors.c(&t.colors.border), 1.0);
    }
}

fn label_col(m: &Metrics) -> i32 {
    ((118.0 * m.font_size / 11.0) as i32).clamp(118, 156)
}

fn title_text(ctx: &cairo::Context, x: i32, y: i32, w: i32,
              m: &Metrics, t: &Theme, title: &str, body: &str) -> i32 {
    let mut cy = y;
    markhor_render::draw_text_box(ctx, x as f64, cy as f64, w as f64,
        &m.font_family, m.heading_font_size, markhor_render::Weight::Bold,
        t.colors.c(&t.colors.text), title, false);
    cy += markhor_render::line_height(m, m.heading_font_size) as i32 + m.spacing_xs;
    if !body.is_empty() {
        let h = markhor_render::draw_text_multiline(ctx, x as f64, cy as f64,
            w as f64, &m.font_family, m.font_size,
            markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary), body, 6, false);
        cy += h as i32 + m.spacing_sm;
    }
    cy
}

// ---- Alert sheet -----------------------------------------------------------

#[derive(Debug, Clone)]
pub struct AlertButton {
    pub label: String,
    pub destructive: bool,
}

pub struct AlertSheet {
    pub title: String,
    pub body: String,
    pub buttons: Vec<AlertButton>,
    /// Index Enter activates; Esc activates `cancel`.
    pub default: usize,
    pub cancel: usize,
    hits: Hits,
    pub standalone: bool,
}

impl AlertSheet {
    pub fn new(title: &str, body: &str, buttons: Vec<AlertButton>,
               default: usize, cancel: usize) -> AlertSheet {
        AlertSheet {
            title: title.into(), body: body.into(), buttons,
            default, cancel, hits: Hits::default(), standalone: false,
        }
    }
    /// Two-button confirm: Cancel / confirm (mac order:
    /// cancel left, default right).
    pub fn confirm(title: &str, body: &str, confirm: &str,
                   destructive: bool) -> AlertSheet {
        AlertSheet::new(title, body, vec![
            AlertButton { label: "Cancel".into(), destructive: false },
            AlertButton { label: confirm.into(), destructive },
        ], 1, 0)
    }
    /// Card size, so a standalone host opens exactly this
    /// window (S12-007).
    pub fn preferred_size(&self, ctx: &cairo::Context, m: &Metrics) -> (i32, i32) {
        let w = m.auth_sheet_width.max(320);
        let body_h = if self.body.is_empty() { 0 } else {
            markhor_render::wrapped_text_height(ctx, (w - 2 * m.card_padding) as f64,
                &m.font_family, m.font_size, markhor_render::Weight::Normal,
                &self.body, 6).0 as i32
        };
        (w, m.card_padding * 2
            + markhor_render::line_height(m, m.heading_font_size) as i32
            + m.spacing_xs + body_h + m.spacing_md
            + m.button_height + m.spacing_sm)
    }
    pub fn paint(&mut self, ctx: &cairo::Context, win_w: i32, win_h: i32,
                 m: &Metrics, t: &Theme) {
        let (w, h) = self.preferred_size(ctx, m);
        let c = sheet_card(ctx, (0, 0, win_w, win_h), w, h, self.standalone, m, t);
        let x = c.0 + m.card_padding;
        let cw = c.2 - 2 * m.card_padding;
        title_text(ctx, x, c.1 + m.card_padding, cw, m, t,
            &self.title.clone(), &self.body.clone());
        // Buttons right-aligned, measured widths, token gap.
        self.hits = Hits::default();
        let labels: Vec<&str> = self.buttons.iter()
            .map(|b| b.label.as_str()).collect();
        let widths = crate::dialog_button_widths(ctx, &labels, m);
        let total: i32 = widths.iter().sum::<i32>()
            + m.spacing_sm * (widths.len() as i32 - 1).max(0);
        let mut bx = c.0 + c.2 - m.card_padding - total;
        let by = c.1 + c.3 - m.card_padding - m.button_height;
        for (i, b) in self.buttons.clone().iter().enumerate() {
            if b.destructive {
                // 2026-12-21: white ink on a minimally
                // deepened red (readable_on chose black).
                let (fill, ink) = markhor_theme::filled_pair("#ff3b30");
                markhor_render::fill_rounded(ctx, bx as f64, by as f64,
                    widths[i] as f64, m.button_height as f64,
                    m.control_radius, fill);
                markhor_render::draw_text_box_vcenter(ctx, bx as f64, by as f64,
                    widths[i] as f64, m.button_height as f64,
                    &m.font_family, m.font_size,
                    markhor_render::Weight::Semibold,
                    ink, &b.label, true);
                self.hits.push(bx, by, widths[i], m.button_height,
                    &format!("alert:{}", i));
            } else {
                bordered_button(ctx, &mut self.hits, bx, by, widths[i],
                    &b.label, i == self.default,
                    &format!("alert:{}", i), m, t);
            }
            bx += widths[i] + m.spacing_sm;
        }
    }
    pub fn press(&mut self, x: i32, y: i32) -> SheetOutcome<usize> {
        match self.hits.at(x, y) {
            Some(a) => match a.strip_prefix("alert:")
                .and_then(|n| n.parse::<usize>().ok()) {
                Some(i) if i == self.cancel => SheetOutcome::Cancelled,
                Some(i) => SheetOutcome::Done(i),
                None => SheetOutcome::Pending,
            },
            None => SheetOutcome::Pending,
        }
    }
    pub fn key(&mut self, key: &Key) -> SheetOutcome<usize> {
        match key {
            Key::Enter => SheetOutcome::Done(self.default),
            Key::Escape => SheetOutcome::Cancelled,
            _ => SheetOutcome::Pending,
        }
    }
    pub fn log_line(&self) -> String {
        format!("ALERT_SHEET title={:?} buttons={}",
            self.title, self.buttons.len())
    }
}

// ---- Colour panel ----------------------------------------------------------

pub const COLOUR_SWATCHES: &[&str] = &[
    "#0071e3", "#0a84ff", "#64d2ff", "#30d158", "#ffd60a", "#ff9f0a",
    "#ff375f", "#bf5af2", "#8e8e93", "#1d1d1f", "#f5f5f7", "#ff3b30",
];

pub struct ColourPanel {
    pub title: String,
    pub rgb: (u8, u8, u8),
    hex: String,
    hex_c: usize,
    hits: Hits,
    slider_rects: [(i32, i32, i32, i32); 3],
    pub standalone: bool,
}

impl ColourPanel {
    pub fn new(title: &str, initial_hex: &str) -> ColourPanel {
        let c = markhor_theme::Rgba::rgb(initial_hex);
        let rgb = ((c.0 * 255.0) as u8, (c.1 * 255.0) as u8,
                   (c.2 * 255.0) as u8);
        ColourPanel {
            title: title.into(), rgb,
            hex: format!("#{:02x}{:02x}{:02x}", rgb.0, rgb.1, rgb.2),
            hex_c: 7, hits: Hits::default(),
            slider_rects: [(0, 0, 0, 0); 3], standalone: false,
        }
    }
    pub fn hex(&self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.rgb.0, self.rgb.1, self.rgb.2)
    }
    fn sync_hex(&mut self) {
        self.hex = self.hex();
        self.hex_c = self.hex.len();
    }
    pub fn paint(&mut self, ctx: &cairo::Context, win_w: i32, win_h: i32,
                 m: &Metrics, t: &Theme) {
        self.paint_in(ctx, (0, 0, win_w, win_h), m, t)
    }
    pub fn preferred_size(&self, m: &Metrics) -> (i32, i32) {
        let pitch = m.form_row_height;
        (m.auth_sheet_width.max(360), m.card_padding * 2
            + markhor_render::line_height(m, m.heading_font_size) as i32
            + m.spacing_md + 44 + m.spacing_md
            + 3 * pitch + pitch + m.button_height + m.spacing_sm)
    }

    /// Paint centred in `r` (Preview's canvas area, so
    /// the retained-scene node clip cannot cut the card).
    pub fn paint_in(&mut self, ctx: &cairo::Context,
                    r: (i32, i32, i32, i32), m: &Metrics, t: &Theme) {
        let pitch = m.form_row_height;
        let (w, h) = self.preferred_size(m);
        let c = sheet_card(ctx, r, w, h, self.standalone, m, t);
        let x = c.0 + m.card_padding;
        let cw = c.2 - 2 * m.card_padding;
        let mut y = title_text(ctx, x, c.1 + m.card_padding, cw, m, t,
            &self.title.clone(), "");
        y += m.spacing_sm;
        // Preview swatch + hex field.
        markhor_render::fill_rounded(ctx, x as f64, y as f64, 64.0, 36.0,
            m.radius_md, markhor_theme::Rgba::rgb(&self.hex()));
        markhor_render::stroke_rounded(ctx, x as f64, y as f64, 64.0, 36.0,
            m.radius_md, t.colors.c(&t.colors.border), 1.0);
        self.hits = Hits::default();
        text_field(ctx, &mut self.hits, x + 76, y + 4, 110,
            &self.hex.clone(), self.hex_c, true, "#rrggbb",
            "colour:hex", m, t);
        let preview_h = 36;
        y += preview_h + m.spacing_sm + m.spacing_md;
        // RGB sliders (press/drag sets the channel).
        let labels = ["Red", "Green", "Blue"];
        let vals = [self.rgb.0, self.rgb.1, self.rgb.2];
        for i in 0..3 {
            markhor_render::draw_text_box_vcenter(ctx, x as f64, y as f64,
                48.0, m.button_height as f64, &m.font_family,
                m.font_size, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text), labels[i], false);
            let sx = x + 56;
            let sw = cw - 56 - 44;
            crate::volume_slider_w(ctx, &mut self.hits, sx, y,
                (vals[i] as i32 * 100 + 127) / 255, sw, m, t);
            // Retag the slider hit for this channel.
            self.slider_rects[i] = (sx, y, sw, m.button_height);
            markhor_render::draw_text_box_vcenter(ctx, (sx + sw + 8) as f64,
                y as f64, 36.0, m.button_height as f64, &m.font_family,
                m.font_size, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                &vals[i].to_string(), false);
            y += pitch;
        }
        // Swatch grid.
        let mut sx = x;
        for (i, s) in COLOUR_SWATCHES.iter().enumerate() {
            let col = markhor_theme::Rgba::rgb(s);
            ctx.arc(sx as f64 + 11.0, y as f64 + 11.0, 11.0,
                0.0, std::f64::consts::TAU);
            markhor_render::set(ctx, col);
            let _ = ctx.fill();
            if self.hex().eq_ignore_ascii_case(s) {
                markhor_render::stroke_rounded(ctx, sx as f64, y as f64,
                    22.0, 22.0, 11.0, t.colors.c(&t.colors.text), 2.0);
            }
            self.hits.push(sx, y, 22, 22, &format!("colour:swatch:{}", i));
            let swatch_d = 22;
            sx += swatch_d + m.spacing_sm + 2;
        }
        y += pitch;
        let by = c.1 + c.3 - m.card_padding - m.button_height;
        let _ = y;
        let bw = crate::dialog_button_widths(ctx, &["Cancel", "Choose"], m)[0];
        bordered_button(ctx, &mut self.hits,
            c.0 + c.2 - m.card_padding - 2 * bw - m.spacing_sm, by, bw, "Cancel", false,
            "colour:cancel", m, t);
        bordered_button(ctx, &mut self.hits,
            c.0 + c.2 - m.card_padding - bw, by, bw, "Choose", true,
            "colour:choose", m, t);
    }
    pub fn press(&mut self, x: i32, y: i32) -> SheetOutcome<String> {
        // Sliders first (their hits say "volume").
        for i in 0..3 {
            let r = self.slider_rects[i];
            if x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3 {
                let v = crate::volume_at_x(x, r.0, r.2);
                let byte = ((v * 255 + 50) / 100).clamp(0, 255) as u8;
                match i {
                    0 => self.rgb.0 = byte,
                    1 => self.rgb.1 = byte,
                    _ => self.rgb.2 = byte,
                }
                self.sync_hex();
                return SheetOutcome::Pending;
            }
        }
        match self.hits.at(x, y).as_deref() {
            Some("colour:cancel") => SheetOutcome::Cancelled,
            Some("colour:choose") => SheetOutcome::Done(self.hex()),
            Some(a) => {
                if let Some(n) = a.strip_prefix("colour:swatch:")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    if let Some(s) = COLOUR_SWATCHES.get(n) {
                        let standalone = self.standalone;
                        *self = ColourPanel::new(&self.title.clone(), s);
                        self.standalone = standalone;
                    }
                }
                SheetOutcome::Pending
            }
            None => SheetOutcome::Pending,
        }
    }
    pub fn key(&mut self, key: &Key) -> SheetOutcome<String> {
        match key {
            Key::Enter => SheetOutcome::Done(self.hex()),
            Key::Escape => SheetOutcome::Cancelled,
            _ => {
                if edit_line(&mut self.hex, &mut self.hex_c, key) {
                    let h = self.hex.trim().to_string();
                    if h.len() == 7 && h.starts_with('#')
                        && h[1..].chars().all(|c| c.is_ascii_hexdigit())
                    {
                        let c = markhor_theme::Rgba::rgb(&h);
                        self.rgb = ((c.0 * 255.0) as u8,
                            (c.1 * 255.0) as u8, (c.2 * 255.0) as u8);
                    }
                }
                SheetOutcome::Pending
            }
        }
    }
    pub fn log_line(&self) -> String {
        format!("COLOUR_PANEL hex={}", self.hex())
    }
}

// ---- Print sheet -----------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct Printer {
    pub name: String,
    pub is_default: bool,
    /// lpoptions -l rows: (key, choices, default choice).
    pub options: Vec<(String, Vec<String>, String)>,
}

impl Printer {
    pub fn option_choices(&self, keys: &[&str]) -> Option<&(String, Vec<String>, String)> {
        self.options.iter().find(|(k, _, _)| keys.contains(&k.as_str()))
    }
}

/// Parse `lpstat -p` ("printer NAME is idle. ...") and
/// `lpstat -d` ("system default destination: NAME").
pub fn parse_lpstat(p_out: &str, d_out: &str) -> Vec<Printer> {
    let default = d_out.lines().find_map(|l| {
        l.split("destination:").nth(1).map(|s| s.trim().to_string())
    });
    let mut out = Vec::new();
    for line in p_out.lines() {
        let mut parts = line.split_whitespace();
        if parts.next() == Some("printer") {
            if let Some(name) = parts.next() {
                out.push(Printer {
                    is_default: default.as_deref() == Some(name),
                    name: name.to_string(),
                    options: Vec::new(),
                });
            }
        }
    }
    out
}

/// Parse `lpoptions -p NAME -l` lines:
/// "ColorModel/Color Model: *Gray RGB" (default starred).
pub fn parse_lpoptions(out: &str) -> Vec<(String, Vec<String>, String)> {
    let mut rows = Vec::new();
    for line in out.lines() {
        let Some((head, rest)) = line.split_once(':') else { continue };
        let key = head.split('/').next().unwrap_or("").trim().to_string();
        if key.is_empty() {
            continue;
        }
        let mut choices = Vec::new();
        let mut default = String::new();
        for tok in rest.split_whitespace() {
            if let Some(d) = tok.strip_prefix('*') {
                default = d.to_string();
                choices.push(d.to_string());
            } else {
                choices.push(tok.to_string());
            }
        }
        if default.is_empty() {
            default = choices.first().cloned().unwrap_or_default();
        }
        rows.push((key, choices, default));
    }
    rows
}

pub struct PrintSheet {
    pub file: PathBuf,
    pub printers: Vec<Printer>,
    pub selected: usize,
    pub copies: u32,
    /// "" or "all" = all pages; else an lp page range.
    pub pages: String,
    pages_c: usize,
    /// Chosen values keyed by CUPS option key.
    pub chosen: std::collections::HashMap<String, String>,
    pub status: String,
    hits: Hits,
    thumb: Option<cairo::ImageSurface>,
    pub standalone: bool,
}

impl PrintSheet {
    /// Collect printers + options from CUPS (lpstat /
    /// lpoptions on PATH — proof fixtures substitute
    /// them, disclosed). No CUPS = empty list, sheet
    /// says so honestly and Print stays disabled.
    pub fn collect(file: PathBuf) -> PrintSheet {
        // Batch B: bounded — a hung CUPS must not freeze
        // the sheet (was: unbounded output() per printer).
        let run = |args: &[&str]| -> String {
            crate::hw_async::run_timed(args[0], &args[1..],
                crate::hw_async::QUERY_TIMEOUT)
                .unwrap_or_default()
        };
        let mut printers = parse_lpstat(&run(&["lpstat", "-p"]),
            &run(&["lpstat", "-d"]));
        for p in &mut printers {
            p.options = parse_lpoptions(
                &run(&["lpoptions", "-p", &p.name, "-l"]));
        }
        PrintSheet::with_printers(file, printers)
    }
    pub fn with_printers(file: PathBuf, printers: Vec<Printer>) -> PrintSheet {
        let selected = printers.iter().position(|p| p.is_default)
            .unwrap_or(0);
        let thumb = crate::load_image_cached(&file, 160);
        PrintSheet {
            file, printers, selected, copies: 1,
            pages: String::new(), pages_c: 0,
            chosen: Default::default(), status: String::new(),
            hits: Hits::default(), thumb, standalone: false,
        }
    }
    pub fn printer(&self) -> Option<&Printer> {
        self.printers.get(self.selected)
    }
    fn chosen_or_default(&self, keys: &[&str]) -> Option<(String, String)> {
        let p = self.printer()?;
        let (k, _, d) = p.option_choices(keys)?;
        Some((k.clone(),
            self.chosen.get(k).cloned().unwrap_or_else(|| d.clone())))
    }
    /// The exact lp argv Print runs. Pure — unit-tested
    /// and logged before execution, never a blind lp.
    pub fn lp_argv(&self) -> Option<Vec<String>> {
        let p = self.printer()?;
        let mut argv = vec!["lp".to_string(), "-d".into(), p.name.clone()];
        if self.copies > 1 {
            argv.push("-n".into());
            argv.push(self.copies.to_string());
        }
        let pages = self.pages.trim();
        if !pages.is_empty() && !pages.eq_ignore_ascii_case("all") {
            argv.push("-P".into());
            argv.push(pages.to_string());
        }
        for keys in [
            &["ColorModel", "PrintoutMode", "Color"][..],
            &["Duplex", "sides"][..],
            &["orientation-requested", "Orientation"][..],
            &["PageSize", "media"][..],
        ] {
            if let Some((k, v)) = self.chosen_or_default(keys) {
                // Only pass options the owner changed from
                // the printer default, plus colour/duplex
                // always (they are the visible choices).
                let is_default = self.printer()
                    .and_then(|p| p.option_choices(keys))
                    .map(|(_, _, d)| *d == v).unwrap_or(true);
                if !is_default || keys[0] == "ColorModel"
                    || keys[0] == "Duplex"
                {
                    argv.push("-o".into());
                    argv.push(format!("{}={}", k, v));
                }
            }
        }
        argv.push(self.file.to_string_lossy().to_string());
        Some(argv)
    }
    /// Run lp with lp_argv; returns a status line.
    pub fn print(&mut self) -> Result<String, String> {
        let argv = self.lp_argv()
            .ok_or_else(|| "no printer available".to_string())?;
        println!("PRINT_SHEET_LP {:?}", argv);
        let args: Vec<&str> = argv[1..].iter().map(|a| a.as_str()).collect();
        match crate::hw_async::run_timed(&argv[0], &args,
            std::time::Duration::from_secs(15)) {
            Ok(_) => Ok(format!("Sent to {}",
                self.printer().map(|p| p.name.as_str()).unwrap_or("printer"))),
            Err(e) => Err(format!("Print failed: {}", e)),
        }
    }
    fn option_row(&mut self, ctx: &cairo::Context, x: i32, y: i32,
                  cw: i32, label: &str, keys: &[&str], pitch: i32,
                  m: &Metrics, t: &Theme) -> i32 {
        let Some((key, choices, _)) = self.printer()
            .and_then(|p| p.option_choices(keys)).cloned()
        else {
            return y;
        };
        let cur = self.chosen.get(&key).cloned()
            .unwrap_or_else(|| self.printer()
                .and_then(|p| p.option_choices(keys))
                .map(|(_, _, d)| d.clone()).unwrap_or_default());
        markhor_render::draw_text_box_vcenter(ctx, x as f64, y as f64,
            (label_col(m) - 8) as f64, m.button_height as f64,
            &m.font_family, m.font_size,
            markhor_render::Weight::Normal, t.colors.c(&t.colors.text),
            label, false);
        let mut bx = x + label_col(m);
        for choice in &choices {
            let bw = button_width(ctx, choice, m).max(56);
            if bx + bw > x + cw {
                break;
            }
            bordered_button(ctx, &mut self.hits, bx, y, bw, choice,
                *choice == cur,
                &format!("print:opt:{}:{}", key, choice), m, t);
            bx += bw + m.spacing_sm;
        }
        y + pitch
    }
    fn opt_rows(&self) -> i32 {
        ["ColorModel", "Duplex", "orientation-requested", "PageSize"].iter()
            .filter(|k| self.printer()
                .map(|p| p.option_choices(&[k]).is_some())
                .unwrap_or(false)).count() as i32
    }
    fn card_h(&self, m: &Metrics, pitch: i32) -> i32 {
        m.card_padding * 2
            + markhor_render::line_height(m, m.heading_font_size) as i32
            + markhor_render::line_height(m, m.font_size) as i32
            + m.spacing_md + m.spacing_xs
            + (self.printers.len().max(1) as i32) * m.sidebar_row_height
            // S12-009: the no-printer line wraps to two lines;
            // reserve them instead of truncating it.
            + if self.printers.is_empty() {
                markhor_render::line_height(m, m.font_size) as i32
              } else { 0 }
            + m.spacing_sm + pitch * (2 + self.opt_rows())
            + m.button_height + m.spacing_sm
    }
    pub fn preferred_size(&self, m: &Metrics) -> (i32, i32) {
        ((m.auth_sheet_width + 140).max(520), self.card_h(m, m.form_row_height))
    }
    pub fn paint(&mut self, ctx: &cairo::Context, win_w: i32, win_h: i32,
                 m: &Metrics, t: &Theme) {
        self.paint_in(ctx, (0, 0, win_w, win_h), m, t)
    }

    /// Paint centred in `r` (Preview's canvas area, so
    /// the retained-scene node clip cannot cut the card).
    pub fn paint_in(&mut self, ctx: &cairo::Context,
                    r: (i32, i32, i32, i32), m: &Metrics, t: &Theme) {
        let mut pitch = m.form_row_height;
        let opt_rows = self.opt_rows();
        let h = self.card_h(m, pitch);
        // Shrink row pitch before clipping content.
        let avail = if self.standalone { r.3 } else { r.3 - 32 };
        if h > avail && opt_rows + 2 > 0 {
            let over = h - avail;
            pitch = (pitch - over / (opt_rows + 2) - 1).max(36);
        }
        let (w, _) = self.preferred_size(m);
        let h = self.card_h(m, pitch);
        let c = sheet_card(ctx, r, w, h, self.standalone, m, t);
        let x = c.0 + m.card_padding;
        let cw = c.2 - 2 * m.card_padding;
        let name = self.file.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| self.file.to_string_lossy().to_string());
        let mut y = title_text(ctx, x, c.1 + m.card_padding, cw, m, t,
            "Print", &name);
        y += m.spacing_xs;
        self.hits = Hits::default();
        // Preview thumbnail at the right of the printer list.
        if let Some(thumb) = &self.thumb {
            let tw = thumb.width().min(120);
            let th = thumb.height().min(90);
            let _ = ctx.save();
            markhor_render::rounded_rect(ctx, (x + cw - tw) as f64, y as f64,
                tw as f64, th as f64, m.radius_md);
            ctx.clip();
            let _ = ctx.set_source_surface(thumb,
                (x + cw - tw) as f64, y as f64);
            let _ = ctx.paint();
            let _ = ctx.restore();
            markhor_render::stroke_rounded(ctx, (x + cw - tw) as f64, y as f64,
                tw as f64, th as f64, m.radius_md,
                t.colors.c(&t.colors.border), 1.0);
        }
        if self.printers.is_empty() {
            let used = markhor_render::draw_text_multiline(ctx, x as f64, y as f64,
                (cw - 140).max(160) as f64, &m.font_family, m.font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                "No printers found. Add one in Settings > Printers & Scanners.",
                3, false);
            y += (used as i32).max(m.sidebar_row_height);
        }
        for (i, p) in self.printers.clone().iter().enumerate() {
            let label = if p.is_default {
                format!("{} (default)", p.name)
            } else {
                p.name.clone()
            };
            if i == self.selected {
                markhor_render::fill_rounded(ctx, (x - m.spacing_xs) as f64,
                    y as f64, (cw - 140) as f64,
                    (m.sidebar_row_height - 2) as f64,
                    m.selection_radius,
                    t.colors.c(&t.colors.selection).with_alpha(crate::SELECTED_WASH_ALPHA));
            }
            markhor_render::draw_text_box_vcenter(ctx, x as f64, y as f64,
                (cw - 148) as f64, m.sidebar_row_height as f64,
                &m.font_family, m.font_size, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text), &label, false);
            self.hits.push(x - m.spacing_xs, y, cw - 140,
                m.sidebar_row_height, &format!("print:printer:{}", i));
            y += m.sidebar_row_height;
        }
        y += m.spacing_sm;
        // Copies stepper + pages field.
        markhor_render::draw_text_box_vcenter(ctx, x as f64, y as f64, 110.0,
            m.button_height as f64, &m.font_family, m.font_size,
            markhor_render::Weight::Normal, t.colors.c(&t.colors.text),
            "Copies", false);
        let sw = crate::stepper_button_width(m);
        bordered_button(ctx, &mut self.hits, x + label_col(m), y, sw, "−",
            false, "print:copies:-", m, t);
        markhor_render::draw_text_box_vcenter(ctx, (x + label_col(m) + sw + 4) as f64, y as f64,
            36.0, m.button_height as f64, &m.font_family, m.font_size,
            markhor_render::Weight::Normal, t.colors.c(&t.colors.text),
            &self.copies.to_string(), true);
        bordered_button(ctx, &mut self.hits, x + label_col(m) + sw + 44, y, sw, "+",
            false, "print:copies:+", m, t);
        y += pitch;
        markhor_render::draw_text_box_vcenter(ctx, x as f64, y as f64, 110.0,
            m.button_height as f64, &m.font_family, m.font_size,
            markhor_render::Weight::Normal, t.colors.c(&t.colors.text),
            "Pages", false);
        text_field(ctx, &mut self.hits, x + label_col(m), y, 160,
            &self.pages.clone(), self.pages_c, true,
            "All (or 1-3,5)", "print:pages", m, t);
        y += pitch;
        y = self.option_row(ctx, x, y, cw, "Colour",
            &["ColorModel", "PrintoutMode", "Color"], pitch, m, t);
        y = self.option_row(ctx, x, y, cw, "Two-sided",
            &["Duplex", "sides"], pitch, m, t);
        y = self.option_row(ctx, x, y, cw, "Orientation",
            &["orientation-requested", "Orientation"], pitch, m, t);
        y = self.option_row(ctx, x, y, cw, "Paper",
            &["PageSize", "media"], pitch, m, t);
        let _ = y;
        let status = if crate::valid_page_range(&self.pages) {
            self.status.clone()
        } else {
            "Pages must look like 1-3,5 (or All)".to_string()
        };
        crate::draw_status_line(ctx, x as f64,
            (c.1 + c.3 - m.card_padding - m.button_height
                - m.spacing_md - 18) as f64, cw as f64,
            &status, m, t);
        let by = c.1 + c.3 - m.card_padding - m.button_height;
        let bw = crate::dialog_button_widths(ctx, &["Cancel", "Print"], m)[0];
        bordered_button(ctx, &mut self.hits,
            c.0 + c.2 - m.card_padding - 2 * bw - m.spacing_sm, by, bw, "Cancel", false,
            "print:cancel", m, t);
        if self.printers.is_empty() || !crate::valid_page_range(&self.pages) {
            crate::button_state(ctx, &mut self.hits,
                c.0 + c.2 - m.card_padding - bw, by, bw, "Print", true,
                "print:go", crate::ControlState { disabled: true,
                    ..Default::default() }, m, t);
        } else {
            bordered_button(ctx, &mut self.hits,
                c.0 + c.2 - m.card_padding - bw, by, bw, "Print", true,
                "print:go", m, t);
        }
    }
    pub fn press(&mut self, x: i32, y: i32) -> SheetOutcome<()> {
        match self.hits.at(x, y).as_deref() {
            Some("print:cancel") => SheetOutcome::Cancelled,
            Some("print:go") => {
                if crate::valid_page_range(&self.pages) {
                    SheetOutcome::Done(())
                } else {
                    SheetOutcome::Pending
                }
            }
            Some("print:copies:-") => {
                self.copies = self.copies.saturating_sub(1).max(1);
                SheetOutcome::Pending
            }
            Some("print:copies:+") => {
                self.copies = (self.copies + 1).min(99);
                SheetOutcome::Pending
            }
            Some(a) => {
                if let Some(n) = a.strip_prefix("print:printer:")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    if n < self.printers.len() {
                        self.selected = n;
                    }
                } else if let Some(rest) = a.strip_prefix("print:opt:") {
                    if let Some((k, v)) = rest.split_once(':') {
                        self.chosen.insert(k.to_string(), v.to_string());
                    }
                }
                SheetOutcome::Pending
            }
            None => SheetOutcome::Pending,
        }
    }
    pub fn key(&mut self, key: &Key) -> SheetOutcome<()> {
        match key {
            Key::Escape => SheetOutcome::Cancelled,
            Key::Enter => {
                if self.printers.is_empty()
                    || !crate::valid_page_range(&self.pages) {
                    SheetOutcome::Pending
                } else {
                    SheetOutcome::Done(())
                }
            }
            _ => {
                edit_line(&mut self.pages, &mut self.pages_c, key);
                SheetOutcome::Pending
            }
        }
    }
    pub fn log_line(&self) -> String {
        format!("PRINT_SHEET file={} printers={} selected={} copies={}",
            self.file.display(), self.printers.len(),
            self.printer().map(|p| p.name.as_str()).unwrap_or("none"),
            self.copies)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_printers() -> Vec<Printer> {
        let mut ps = parse_lpstat(
            "printer Office is idle.  enabled since today\n\
             printer PDF is idle.  enabled since today\n",
            "system default destination: Office\n");
        ps[0].options = parse_lpoptions(
            "ColorModel/Color Model: *RGB Gray\n\
             Duplex/Two-Sided: *None DuplexNoTumble DuplexTumble\n\
             PageSize/Media Size: *A4 Letter\n");
        ps
    }

    #[test]
    fn lpstat_and_lpoptions_parse() {
        let ps = fixture_printers();
        assert_eq!(ps.len(), 2);
        assert!(ps[0].is_default && !ps[1].is_default);
        let (k, choices, d) = &ps[0].options[0];
        assert_eq!(k, "ColorModel");
        assert_eq!(choices, &["RGB", "Gray"]);
        assert_eq!(d, "RGB");
    }

    #[test]
    fn lp_argv_carries_choices() {
        let mut sheet = PrintSheet::with_printers(
            PathBuf::from("/tmp/doc.pdf"), fixture_printers());
        sheet.copies = 3;
        sheet.pages = "1-3".into();
        sheet.chosen.insert("ColorModel".into(), "Gray".into());
        sheet.chosen.insert("Duplex".into(), "DuplexNoTumble".into());
        let argv = sheet.lp_argv().unwrap();
        assert_eq!(argv, vec!["lp", "-d", "Office", "-n", "3",
            "-P", "1-3", "-o", "ColorModel=Gray",
            "-o", "Duplex=DuplexNoTumble", "/tmp/doc.pdf"]);
    }

    #[test]
    fn no_printer_no_argv() {
        let sheet = PrintSheet::with_printers(
            PathBuf::from("/tmp/doc.pdf"), Vec::new());
        assert!(sheet.lp_argv().is_none());
    }

    /// ARGB32 pixel as (r, g, b), little-endian BGRA.
    fn px(surf: &mut cairo::ImageSurface, x: i32, y: i32) -> (i32, i32, i32) {
        surf.flush();
        let stride = surf.stride() as usize;
        let data = surf.data().unwrap();
        let i = y as usize * stride + x as usize * 4;
        (data[i + 2] as i32, data[i + 1] as i32, data[i] as i32)
    }

    #[test]
    fn dark_scrim_dims_and_standalone_alert_has_no_grey_frame() {
        // 2026-12-21 owner screenshot: dark-mode Log Out
        // dialog in a thick opaque grey slab. The scrim was
        // colors.text (#f5f5f7 dark) at 0.32 in a window
        // 32 px larger than the card, comp-off. Two halves,
        // measured in pixels on the real painters:
        let m = Metrics::default();
        let t = Theme::builtin("dark");
        let surface = t.colors.c(&t.colors.surface);
        let surf_rgb = ((surface.0 * 255.0).round() as i32,
                        (surface.1 * 255.0).round() as i32,
                        (surface.2 * 255.0).round() as i32);

        // (1) Overlay alert over a dark window: the scrim
        // corner must be DARKER than the content under it
        // (black 0.32 -> 0.68x), never the old grey wash
        // (0.32 * 245 + 0.68 * 44 ~= 108).
        let mut surf = markhor_render::new_surface(800, 600);
        {
            let ctx = cairo::Context::new(&surf).unwrap();
            markhor_render::set(&ctx, surface.with_alpha(1.0));
            ctx.rectangle(0.0, 0.0, 800.0, 600.0);
            let _ = ctx.fill();
            let mut a = AlertSheet::confirm(
                "Are you sure you want to log out?",
                "All applications will quit. Unsaved changes may be lost.",
                "Log Out", false);
            a.paint(&ctx, 800, 600, &m, &t);
        }
        let corner = px(&mut surf, 4, 4);
        for (got, bg) in [corner.0, corner.1, corner.2].iter()
            .zip([surf_rgb.0, surf_rgb.1, surf_rgb.2])
        {
            assert!(*got < bg, "scrim must dim: corner {corner:?} bg {surf_rgb:?}");
            assert!((got - (bg as f64 * 0.68).round() as i32).abs() <= 2,
                "scrim must be black 0.32: corner {corner:?} bg {surf_rgb:?}");
        }

        // (2) Standalone alert at exactly preferred_size
        // (the panel Log Out window): the card reaches every
        // edge — edge pixels are the surface colour, with no
        // scrim margin of any colour around it.
        let mut a = AlertSheet::confirm(
            "Are you sure you want to log out?",
            "All applications will quit. Unsaved changes may be lost.",
            "Log Out", false);
        a.standalone = true;
        let (w, h) = {
            let s = markhor_render::new_surface(4, 4);
            let ctx = cairo::Context::new(&s).unwrap();
            a.preferred_size(&ctx, &m)
        };
        let mut surf = markhor_render::new_surface(w, h);
        {
            let ctx = cairo::Context::new(&surf).unwrap();
            a.paint(&ctx, w, h, &m, &t);
        }
        // r100fix1: comp-on the standalone card is
        // translucent (premultiplied surface x popup
        // alpha over transparency); comp-off solid.
        let alpha = m.popup_card_alpha(false);
        assert!(alpha < 1.0);
        let want = ((surf_rgb.0 as f64 * alpha).round() as i32,
                    (surf_rgb.1 as f64 * alpha).round() as i32,
                    (surf_rgb.2 as f64 * alpha).round() as i32);
        for (x, y) in [(2, h / 2), (w - 3, 2), (w / 2, 2), (2, h - 3)] {
            let got = px(&mut surf, x, y);
            assert!((got.0 - want.0).abs() <= 1
                    && (got.1 - want.1).abs() <= 1
                    && (got.2 - want.2).abs() <= 1,
                "standalone card must reach the edge translucent at {x},{y} of {w}x{h}: got {got:?} want {want:?}");
        }
        set_standalone_comp_off(true);
        let mut surf = markhor_render::new_surface(w, h);
        {
            let ctx = cairo::Context::new(&surf).unwrap();
            a.paint(&ctx, w, h, &m, &t);
        }
        set_standalone_comp_off(false);
        for (x, y) in [(2, h / 2), (w - 3, 2), (w / 2, 2), (2, h - 3)] {
            let got = px(&mut surf, x, y);
            assert_eq!(got, surf_rgb,
                "comp-off standalone card must be solid at {x},{y} of {w}x{h}");
        }
    }

    #[test]
    fn alert_and_colour_keys() {
        let mut a = AlertSheet::confirm("Delete?", "Sure?", "Delete", true);
        assert_eq!(a.key(&Key::Escape), SheetOutcome::Cancelled);
        assert_eq!(a.key(&Key::Enter), SheetOutcome::Done(1));
        let mut c = ColourPanel::new("Colour", "#0071e3");
        assert_eq!(c.hex(), "#0071e3");
        assert_eq!(c.key(&Key::Enter),
            SheetOutcome::Done("#0071e3".to_string()));
    }
}
