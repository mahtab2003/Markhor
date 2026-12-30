// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-saver — the screen saver (v0.0.9). Started by markhor-session's
//! idle watcher when the `saver_idle_minutes` token in lock.toml
//! (Settings → Lock Screen) elapses. Shows the current wallpaper —
//! cover-scaled, frost-blurred and dimmed, with a slow Ken Burns
//! drift — plus the date and a large clock, macOS-style. Any real
//! input dismisses it: to the lock screen when `require_password`
//! is set in lock.toml (the default), straight back to the session
//! otherwise. Like markhor-lock, the backdrop is built from the
//! wallpaper FILE, never a desktop snapshot, so no window content
//! can leak onto it.

use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;

use markhor_theme::{LiveTheme, Rgba};

type Conn = markhor_x11::Conn;

struct SaverCfg {
    require_password: bool,
    dim_alpha: f64,
    drift_seconds: f64,
    /// Batch 7 style: wallpaper | clock.
    style: String,
}

fn saver_cfg() -> SaverCfg {
    let v = markhor_core::read_toml_json(&markhor_core::config_file("lock.toml"));
    SaverCfg {
        require_password: v.get("require_password").and_then(|x| x.as_bool()).unwrap_or(true),
        dim_alpha: v
            .get("saver_dim_alpha")
            .and_then(|x| x.as_f64())
            .filter(|n| n.is_finite())
            .unwrap_or(0.35)
            .clamp(0.0, 0.85),
        drift_seconds: v
            .get("saver_drift_seconds")
            .and_then(|x| x.as_f64())
            .filter(|n| n.is_finite())
            .unwrap_or(90.0)
            .clamp(5.0, 3600.0),
        style: v.get("saver_style").and_then(|x| x.as_str()).unwrap_or("wallpaper").to_string(),
    }
}

struct Saver {
    conn: Conn,
    win: Window,
    w: i32,
    h: i32,
    theme: LiveTheme,
    cfg: SaverCfg,
    bg: Option<cairo::ImageSurface>,
    bg_for: Option<String>,
    /// Retained scene (v0.0.42): backdrop (blurred wallpaper
    /// + dim layer) / date / clock nodes. The Ken Burns zoom
    /// is quantised to 0.005 steps in the backdrop version,
    /// so most per-second ticks repaint nothing (0/0) and a
    /// minute change repaints the clock node only; the
    /// backdrop repaints only when the quantised zoom step
    /// changes. Named deltas: drift advances in 0.005 zoom
    /// steps instead of continuously; text grayscale AA on
    /// the transparent retained rasters.
    scene: markhor_render::scene::Scene,
    started: std::time::Instant,
    motion_acc: f64,
    last_xy: Option<(i32, i32)>,
    last_motion: std::time::Instant,
    last_lock_try: std::time::Instant,
}

impl Saver {
    /// v0.0.229: effective spec for the current Place
    /// (see markhor-lock; the saver ignored wallpapers.toml).
    fn current_spec(&self) -> markhor_theme::wallpaper::Spec {
        if self.cfg.style == "clock" {
            return markhor_theme::wallpaper::Spec::solid("#0b1026");
        }
        let space = markhor_x11::current_desktop(&self.conn, 0);
        markhor_theme::wallpaper::Store::load().effective(space, &self.theme.theme)
    }

    /// Blurred wallpaper backdrop, built once: spec ->
    /// shared layout -> frost blur. The Ken Burns zoom
    /// in draw() paints over a fallback-colour fill, so
    /// Fit/Center bars stay the surround colour instead
    /// of exposing an edge.
    fn build_bg(&mut self, spec: &markhor_theme::wallpaper::Spec) {
        self.bg_for = Some(format!(
            "{}|{}",
            spec.key(),
            self.theme.theme.colors.wallpaper_fallback
        ));
        let scaled = cairo::ImageSurface::create(cairo::Format::ARgb32, self.w, self.h)
            .expect("saver bg");
        {
            let ctx = cairo::Context::new(&scaled).unwrap();
            markhor_render::paint_wallpaper(
                &ctx,
                spec,
                &self.theme.theme,
                0.0,
                0.0,
                self.w as f64,
                self.h as f64,
            );
        }
        self.bg = Some(markhor_render::blur_surface(
            &scaled,
            self.w,
            self.h,
            self.theme.metrics.blur_divisor,
        ));
    }

    fn draw(&mut self) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let gen = self.theme.generation;
        let (w, h) = (self.w, self.h);
        let spec = self.current_spec();
        let bg_key = format!("{}|{}", spec.key(), t.colors.wallpaper_fallback);
        if self.bg_for.as_deref() != Some(bg_key.as_str()) {
            self.build_bg(&spec);
        }
        // Ken Burns drift: a slow 1.00 -> 1.05 -> 1.00 zoom
        // over saver_drift_seconds; frozen under Reduce
        // Motion, like every other shell animation. Quantised
        // to 0.005 steps for the retained backdrop node.
        let zoom_raw = if m.reduce_motion {
            1.0
        } else {
            let phase = (self.started.elapsed().as_secs_f64() % self.cfg.drift_seconds)
                / self.cfg.drift_seconds;
            1.0 + 0.05 * (0.5 - 0.5 * (phase * std::f64::consts::TAU).cos())
        };
        let zoom = (zoom_raw * 200.0).round() / 200.0;
        let cx = w as f64 / 2.0;
        let date_line = std::process::Command::new("date")
            .arg("+%A, %B %-d")
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        let clock = std::process::Command::new("date")
            .arg(markhor_core::clock_date_fmt()) // S14-243
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        let date_size = m.font_size + 6.0;
        let clock_size = m.font_size * 4.5;
        let scratch = markhor_render::new_surface(4, 4);
        let sctx = cairo::Context::new(&scratch).unwrap();
        let (date_tw, date_th) = markhor_render::text_size(&sctx, &m.font_family, date_size, markhor_render::Weight::Semibold, &date_line);
        let (clock_tw, clock_th) = markhor_render::text_size(&sctx, &m.font_family, clock_size, markhor_render::Weight::Bold, &clock);
        drop(sctx);
        let pad = 6i32;
        let hug = |tw: f64, th: f64, top: f64| -> Bounds {
            Bounds::new(
                (cx - tw / 2.0).floor() as i32 - pad,
                top.floor() as i32 - pad,
                tw.ceil() as i32 + 2 * pad,
                th.ceil() as i32 + 2 * pad,
            )
        };
        let ver = |tag: &str, extra: &dyn Fn(&mut VersionBuilder)| -> u64 {
            let mut v = VersionBuilder::new();
            v.str(tag).u64(gen).str(&t.mode);
            extra(&mut v);
            v.finish()
        };
        let dim_alpha = self.cfg.dim_alpha;
        let specs = vec![
            NodeSpec::new(1, Bounds::new(0, 0, w, h), ver("saver-backdrop", &|v: &mut VersionBuilder| {
                v.str(self.bg_for.as_deref().unwrap_or("")).bool(self.bg.is_some()).f64(zoom).f64(dim_alpha);
            })),
            NodeSpec::new(2, hug(date_tw, date_th, 54.0), ver("saver-date", &|v: &mut VersionBuilder| { v.str(&date_line); })),
            NodeSpec::new(3, hug(clock_tw, clock_th, 54.0 + date_size + 10.0), ver("saver-clock", &|v: &mut VersionBuilder| { v.str(&clock); })),
        ];
        let bg = &self.bg;
        let mut scene = std::mem::take(&mut self.scene);
        scene.frame(&self.conn, self.win, w, h, &specs, &mut |id, ctx, _nw, _nh| {
            let mut fo = cairo::FontOptions::new().unwrap();
            fo.set_antialias(cairo::Antialias::Gray);
            ctx.set_font_options(&fo);
            match id {
                1 => {
                    markhor_render::set(ctx, t.colors.c(&t.colors.wallpaper_fallback));
                    ctx.rectangle(0.0, 0.0, w as f64, h as f64);
                    let _ = ctx.fill();
                    if let Some(bg) = bg {
                        ctx.save().unwrap();
                        ctx.translate(w as f64 / 2.0, h as f64 / 2.0);
                        ctx.scale(zoom, zoom);
                        ctx.translate(-(w as f64) / 2.0, -(h as f64) / 2.0);
                        let _ = ctx.set_source_surface(bg, 0.0, 0.0);
                        let _ = ctx.paint();
                        ctx.restore().unwrap();
                    } else {
                        let top = t.colors.c(&t.colors.background);
                        let bottom = t.colors.c(&t.colors.accent).with_alpha(0.55);
                        markhor_render::vertical_gradient(ctx, 0.0, 0.0, w as f64, h as f64, top, bottom);
                    }
                    // Dim layer (token-driven) so the clock
                    // stays legible.
                    markhor_render::set(ctx, Rgba(0.0, 0.0, 0.0, dim_alpha));
                    ctx.rectangle(0.0, 0.0, w as f64, h as f64);
                    let _ = ctx.fill();
                }
                2 => {
                    markhor_render::draw_text(ctx, pad as f64, pad as f64, &m.font_family, date_size, markhor_render::Weight::Semibold, Rgba(1.0, 1.0, 1.0, 0.95), &date_line);
                }
                _ => {
                    markhor_render::draw_text(ctx, pad as f64, pad as f64, &m.font_family, clock_size, markhor_render::Weight::Bold, Rgba(1.0, 1.0, 1.0, 0.95), &clock);
                }
            }
        });
        self.scene = scene;
    }

    /// R8 fail-closed: when a password is required the
    /// saver window stays up until markhor-lock is
    /// actually running. The old order destroyed the saver
    /// first, slept 150 ms with the desktop exposed, and
    /// on spawn failure returned to the UNLOCKED session.
    /// Returns true when the saver should exit; false
    /// keeps it up (next input retries, throttled).
    fn dismiss(&mut self) -> bool {
        if self.cfg.require_password {
            if self.last_lock_try.elapsed() < std::time::Duration::from_secs(1) {
                return false;
            }
            self.last_lock_try = std::time::Instant::now();
            // Resolve beside our own binary first (dev trees
            // are not on PATH), then PATH.
            let lock_bin = std::env::current_exe().ok()
                .and_then(|e| e.parent().map(|d| d.join("markhor-lock")))
                .filter(|p| p.exists())
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| "markhor-lock".into());
            match std::process::Command::new(&lock_bin)
                .stdin(std::process::Stdio::null()).spawn() {
                Ok(mut child) => {
                    std::thread::sleep(std::time::Duration::from_millis(350));
                    match child.try_wait() {
                        Ok(None) => {
                            println!("SAVER_DISMISSED target=lock");
                            markhor_core::log("markhor-saver", "dismissed -> markhor-lock");
                        }
                        _ => {
                            println!("SAVER_LOCK_FAILED lock exited immediately; staying locked");
                            markhor_core::log("markhor-saver",
                                "markhor-lock exited immediately; saver stays up");
                            return false;
                        }
                    }
                }
                Err(e) => {
                    println!("SAVER_LOCK_FAILED spawn {}: {}; staying locked", lock_bin, e);
                    markhor_core::log("markhor-saver",
                        &format!("markhor-lock spawn failed: {}; saver stays up", e));
                    return false;
                }
            }
        } else {
            println!("SAVER_DISMISSED target=session");
            markhor_core::log("markhor-saver", "dismissed -> session");
        }
        let _ = self.conn.ungrab_keyboard(Time::CURRENT_TIME);
        let _ = self.conn.ungrab_pointer(Time::CURRENT_TIME);
        let _ = self.conn.destroy_window(self.win);
        let _ = self.conn.flush();
        true
    }
}

fn main() {
    let (conn, screen) = match markhor_x11::connect() {
        Ok(v) => v,
        Err(e) => {
            markhor_core::log("markhor-saver", &format!("connect failed: {}", e));
            std::process::exit(1);
        }
    };
    let root = markhor_x11::root(&conn, screen);
    let (sw, sh) = markhor_x11::screen_size(&conn, screen);
    let theme = LiveTheme::new();
    let win = markhor_x11::create_window(
        &conn,
        root,
        0,
        0,
        sw,
        sh,
        EventMask::KEY_PRESS | EventMask::EXPOSURE | EventMask::BUTTON_PRESS | EventMask::POINTER_MOTION,
        true,
    )
    .expect("saver window");
    markhor_x11::set_str_property(&conn, win, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), "markhor-saver");
    // S10-010: the Dock drew OVER the saver. _MARKHOR_LOCK
    // is the signal the Dock already unmaps for (lock
    // screen), and ABOVE keeps its restack below us.
    if let Ok(atoms) = markhor_x11::Atoms::load(&conn) {
        markhor_x11::set_cardinal(&conn, win, atoms.markhor_lock, &[1]);
        let _ = conn.change_property(PropMode::REPLACE, win,
            atoms.net_wm_state, AtomEnum::ATOM, 32, 1,
            &atoms.net_wm_state_above.to_ne_bytes());
    }
    let _ = conn.map_window(win);
    let _ = conn.configure_window(win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
    let _ = conn.set_input_focus(InputFocus::PARENT, win, Time::CURRENT_TIME);
    for _ in 0..20 {
        let kg = conn.grab_keyboard(false, win, Time::CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC);
        if let Ok(cookie) = kg {
            if let Ok(reply) = cookie.reply() {
                if reply.status == GrabStatus::SUCCESS {
                    break;
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let _ = conn.grab_pointer(
        false,
        win,
        EventMask::BUTTON_PRESS | EventMask::POINTER_MOTION,
        GrabMode::ASYNC,
        GrabMode::ASYNC,
        win,
        0u32,
        Time::CURRENT_TIME,
    );
    conn.flush().unwrap();

    let mut saver = Saver {
        conn,
        win,
        w: sw as i32,
        h: sh as i32,
        theme,
        cfg: saver_cfg(),
        bg: None,
        bg_for: None,
        scene: markhor_render::scene::Scene::new(),
        started: std::time::Instant::now(),
        motion_acc: 0.0,
        last_xy: None,
        last_motion: std::time::Instant::now(),
        last_lock_try: std::time::Instant::now()
            - std::time::Duration::from_secs(2),
    };
    saver.draw();
    println!("SAVER_READY require_password={}", saver.cfg.require_password);
    markhor_core::log("markhor-saver", "SAVER_READY");

    let mut last_draw = std::time::Instant::now();
    loop {
        let event = match saver.conn.poll_for_event() {
            Ok(Some(e)) => Some(e),
            Ok(None) => None,
            Err(_) => std::process::exit(1),
        };
        match event {
            Some(Event::Expose(_)) => {
                saver.scene.invalidate_present();
                saver.draw();
            }
            Some(Event::KeyPress(_)) | Some(Event::ButtonPress(_)) => {
                if saver.dismiss() { std::process::exit(0); }
            }
            Some(Event::MotionNotify(e)) => {
                let (x, y) = (e.event_x as i32, e.event_y as i32);
                // R8: jitter accumulated forever, so hours of
                // sensor noise eventually woke the saver.
                // Only motion inside a 2 s window counts.
                if saver.last_motion.elapsed() > std::time::Duration::from_secs(2) {
                    saver.motion_acc = 0.0;
                }
                saver.last_motion = std::time::Instant::now();
                if let Some((lx, ly)) = saver.last_xy {
                    saver.motion_acc += (x - lx).abs() as f64 + (y - ly).abs() as f64;
                }
                saver.last_xy = Some((x, y));
                if saver.motion_acc > 12.0 && saver.dismiss() {
                    std::process::exit(0);
                }
            }
            _ => {}
        }
        // Clock + drift redraw once a second.
        if last_draw.elapsed() >= std::time::Duration::from_secs(1) {
            last_draw = std::time::Instant::now();
            saver.theme.poll();
            let _ = saver.conn.configure_window(saver.win,
                &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
            saver.draw();
        } else if event.is_none() {
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        let _ = saver.conn.flush();
    }
}
