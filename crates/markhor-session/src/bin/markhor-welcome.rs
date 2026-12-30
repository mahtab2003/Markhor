// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-welcome — R8 first-run setup. Shown once on a
//! fresh profile (markhor-session decides; existing
//! profiles never see it). Real choices only: appearance
//! (theme.toml, session-scoped — never touches Xfce/GTK/Qt
//! config), idle lock timing (lock.toml), and an honest
//! summary of the defaults. Get Started / Esc / window
//! close writes the welcome-done marker; killing the
//! process leaves it for next login.

use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;

struct Ui {
    hits: Vec<(i32, i32, i32, i32, String)>,
    lock_choice: usize, // index into LOCK_CHOICES
    // R8 measured defect: fixed 640x520 put Get Started
    // under the Dock on a 1024x600 screen. Size adapts to
    // the screen (panel + Dock reserve), layout compresses.
    w: i32,
    h: i32,
}
const LOCK_CHOICES: [(&str, f64); 4] = [
    ("5 min", 5.0), ("10 min", 10.0), ("15 min", 15.0), ("Never", 0.0),
];

/// `apply_choice` is Get Started only. R26: Esc / window
/// close used to apply whatever lock timing was selected
/// (including "Never") as if confirmed; dismissing now
/// seeds defaults without overwriting anything set.
fn seed_defaults(lock_minutes: f64, apply_choice: bool) {
    // Seed lock.toml only with keys the user has not set.
    let path = markhor_core::config_file("lock.toml");
    let mut v = markhor_core::read_toml_json(&path);
    if let Some(obj) = v.as_object_mut() {
        obj.entry("saver_idle_minutes".to_string())
            .or_insert(serde_json::json!(markhor_core::DEFAULT_SAVER_IDLE_MINUTES));
        if apply_choice {
            obj.insert("lock_idle_minutes".into(), serde_json::json!(lock_minutes));
        } else {
            obj.entry("lock_idle_minutes".to_string())
                .or_insert(serde_json::json!(lock_minutes));
        }
        obj.entry("require_password".to_string())
            .or_insert(serde_json::json!(true));
    }
    let _ = markhor_core::write_toml_json(&path, &v);
    let marker = markhor_core::config_file("welcome-done");
    let _ = markhor_core::write_atomic(&marker, "done\n");
    println!("WELCOME_DONE lock_minutes={}", lock_minutes);
    markhor_core::log("markhor-welcome", "first-run setup completed");
}

impl Ui {
    fn paint(&mut self) -> cairo::ImageSurface {
        let theme = markhor_theme::LiveTheme::new();
        let m = &theme.metrics;
        let t = &theme.theme;
        #[allow(non_snake_case)]
        let (W, H) = (self.w, self.h);
        let surf = markhor_render::new_surface(W, H);
        let ctx = cairo::Context::new(&surf).expect("cairo");
        markhor_render::set(&ctx, t.colors.c(&t.colors.background));
        ctx.rectangle(0.0, 0.0, W as f64, H as f64);
        let _ = ctx.fill();
        self.hits.clear();
        let pad = m.card_padding.max(24);
        let inner_w = W - 2 * pad;
        let compact = H < 520;
        let mut y = if compact { 14 } else { pad + 8 };
        let user = std::env::var("USER").unwrap_or_else(|_| "there".into());
        let display = markhor_core::login::display_name(&user);
        markhor_render::draw_text_box(&ctx, pad as f64, y as f64, inner_w as f64,
            &m.font_family, m.heading_font_size + 14.0,
            markhor_render::Weight::Bold, t.colors.c(&t.colors.text),
            &format!("Welcome, {}", display), true);
        y += if compact { 44 } else { 56 };
        markhor_render::draw_text_multiline(&ctx, pad as f64, y as f64,
            inner_w as f64, &m.font_family, m.font_size,
            markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary),
            "This is your first Markhor session. Pick how it looks and when it locks — everything here can be changed later in Settings.",
            3, true);
        y += if compact { 50 } else { 64 };
        // Appearance
        markhor_render::draw_text_box(&ctx, pad as f64, y as f64, inner_w as f64,
            &m.font_family, m.font_size, markhor_render::Weight::Semibold,
            t.colors.c(&t.colors.text), "Appearance", false);
        y += 30;
        let modes = [("Light", "light"), ("Dark", "dark"), ("Auto", "auto")];
        let bw = (inner_w - 2 * m.spacing_sm) / 3;
        for (i, (label, mode)) in modes.iter().enumerate() {
            let x = pad + i as i32 * (bw + m.spacing_sm);
            let selected = t.mode == *mode;
            self.button(&ctx, m, t, x, y, bw, 40, label, selected);
            self.hits.push((x, y, bw, 40, format!("mode:{}", mode)));
        }
        y += 40 + if compact { 10 } else { m.spacing_lg.max(16) };
        // Lock timing
        markhor_render::draw_text_box(&ctx, pad as f64, y as f64, inner_w as f64,
            &m.font_family, m.font_size, markhor_render::Weight::Semibold,
            t.colors.c(&t.colors.text), "Lock screen after idle", false);
        y += 30;
        let bw4 = (inner_w - 3 * m.spacing_sm) / 4;
        for (i, (label, _)) in LOCK_CHOICES.iter().enumerate() {
            let x = pad + i as i32 * (bw4 + m.spacing_sm);
            self.button(&ctx, m, t, x, y, bw4, 40, label, self.lock_choice == i);
            self.hits.push((x, y, bw4, 40, format!("lock:{}", i)));
        }
        y += 40 + m.spacing_md.max(12);
        markhor_render::draw_text_multiline(&ctx, pad as f64, y as f64,
            inner_w as f64, &m.font_family, m.small_font_size + 1.0,
            markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary),
            "Defaults: screen saver after 5 minutes, password required to wake and after sleep. Notifications, Focus and per-app switches live in Settings.",
            3, false);
        // Get Started. R35 (fresh-profile E2E screenshot):
        // pinned to the window bottom, it left a ~160px
        // dead gap under the defaults text at 1280x800.
        // Sit one spacing step under the content instead,
        // never below the bottom padding.
        let gy = (y + 54 + m.spacing_lg.max(16)).min(H - pad - 44);
        let gw = 220;
        let gx = (W - gw) / 2;
        self.button(&ctx, m, t, gx, gy, gw, 44, "Get Started", true);
        self.hits.push((gx, gy, gw, 44, "done".into()));
        surf
    }

    fn button(&self, ctx: &cairo::Context, m: &markhor_theme::Metrics,
              t: &markhor_theme::Theme, x: i32, y: i32, w: i32, h: i32,
              label: &str, primary: bool) {
        markhor_render::fill_rounded(ctx, x as f64, y as f64, w as f64, h as f64,
            m.control_radius,
            if primary { t.colors.accent_pair().0 }
            else { t.colors.c(&t.colors.surface) });
        if !primary {
            markhor_render::stroke_rounded(ctx, x as f64, y as f64, w as f64,
                h as f64, m.control_radius, t.colors.c(&t.colors.border), 1.0);
        }
        markhor_render::draw_text_box_vcenter(ctx, x as f64, y as f64,
            w as f64, h as f64, &m.font_family, m.font_size,
            markhor_render::Weight::Semibold,
            if primary { t.colors.accent_pair().1 }
            else { t.colors.c(&t.colors.text) }, label, true);
    }

    fn hit(&self, x: i32, y: i32) -> Option<String> {
        self.hits.iter().rev()
            .find(|(hx, hy, hw, hh, _)| x >= *hx && x < hx + hw && y >= *hy && y < hy + hh)
            .map(|h| h.4.clone())
    }
}

fn main() {
    let (conn, screen) = match markhor_x11::connect() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("[markhor-welcome] connect failed: {}", e);
            std::process::exit(1);
        }
    };
    let root = markhor_x11::root(&conn, screen);
    let (sw, sh) = markhor_x11::screen_size(&conn, screen);
    let w = 640.min((sw as i32 - 32).max(320));
    let h = 420.min((sh as i32 - 130).max(360));
    let x = ((sw as i32 - w) / 2).max(0);
    let y = ((sh as i32 - h) / 2).max(0);
    let win = markhor_x11::create_window(&conn, root, x as i16, y as i16,
        w as u16, h as u16,
        EventMask::EXPOSURE | EventMask::BUTTON_PRESS | EventMask::KEY_PRESS
            | EventMask::STRUCTURE_NOTIFY,
        false).expect("welcome window");
    markhor_x11::set_str_property(&conn, win, AtomEnum::WM_NAME.into(),
        AtomEnum::STRING.into(), "Welcome to Markhor");
    markhor_appkit::advertise_wm_delete(&conn, win);
    let _ = conn.map_window(win);
    let _ = conn.set_input_focus(InputFocus::PARENT, win, x11rb::CURRENT_TIME);
    let _ = conn.flush();
    println!("WELCOME_READY");
    let mut ui = Ui { hits: Vec::new(), lock_choice: 2, w, h };
    let mut dirty = true;
    loop {
        if dirty {
            let mut surf = ui.paint();
            markhor_render::present(&conn, win, &mut surf, 0, 0);
            let _ = conn.flush();
            dirty = false;
        }
        match conn.poll_for_event() {
            Ok(Some(Event::Expose(_))) => dirty = true,
            // R26: WM resize/maximise left the paint surface
            // and hit rects at the original size.
            Ok(Some(Event::ConfigureNotify(e))) => {
                if e.width as i32 != ui.w || e.height as i32 != ui.h {
                    ui.w = (e.width as i32).max(320);
                    ui.h = (e.height as i32).max(240);
                    dirty = true;
                }
            }
            Ok(Some(ev)) => {
                if markhor_appkit::wm_delete_window_of(&conn, &ev).is_some() {
                    seed_defaults(LOCK_CHOICES[ui.lock_choice].1, false);
                    return;
                }
                match ev {
                    Event::ButtonPress(e) => {
                        dirty = true;
                        if let Some(hit) = ui.hit(e.event_x as i32, e.event_y as i32) {
                            if let Some(mode) = hit.strip_prefix("mode:") {
                                let _ = markhor_theme::Theme::set_mode(mode);
                                println!("WELCOME_MODE {}", mode);
                            } else if let Some(i) = hit.strip_prefix("lock:") {
                                if let Ok(i) = i.parse::<usize>() {
                                    ui.lock_choice = i.min(3);
                                }
                            } else if hit == "done" {
                                seed_defaults(LOCK_CHOICES[ui.lock_choice].1, true);
                                return;
                            }
                        }
                    }
                    Event::KeyPress(e) => {
                        match markhor_appkit::decode_key(e.detail, e.state.into()) {
                            Some(markhor_appkit::Key::Enter) => {
                                seed_defaults(LOCK_CHOICES[ui.lock_choice].1, true);
                                return;
                            }
                            Some(markhor_appkit::Key::Escape) => {
                                seed_defaults(LOCK_CHOICES[ui.lock_choice].1, false);
                                return;
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
            Ok(None) => markhor_x11::wait_readable(&conn, 100),
            Err(_) => std::process::exit(1),
        }
    }
}
