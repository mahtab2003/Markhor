// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-photobooth — Photo Booth, the macOS equivalent.
//!
//! Live webcam preview through ffmpeg's v4l2 input
//! (/dev/video*), effects (Normal / Mono / Sepia / Invert /
//! Edges, pixel ops in camera.rs), countdown capture to
//! ~/Pictures/Photo Booth, a 4-shot strip mode, and a
//! gallery of past shots. With no camera the app says so
//! plainly and offers a clearly-labelled demo test pattern
//! instead of pretending.

mod camera;

use camera::{apply_effect, test_pattern, Capture, Effect, Frame};
use markhor_appkit::{Hits, Key};
use markhor_theme::{LiveTheme, Rgba};
use std::path::PathBuf;
use x11rb::connection::Connection as _;
use x11rb::protocol::Event;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Single,
    Strip,
}

struct Countdown {
    deadline: std::time::Instant,
    shots: Vec<Frame>, // strip shots collected so far
}

struct App {
    conn: markhor_x11::Conn,
    win: u32,
    w: i32,
    h: i32,
    theme: LiveTheme,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    devices: Vec<PathBuf>,
    device_index: usize,
    capture: Option<Capture>,
    capture_started: Option<std::time::Instant>,
    camera_error: Option<String>,
    demo: bool,
    tick: u64,
    frame: Option<Frame>, // latest raw (uneffected) frame
    effect: Effect,
    mode: Mode,
    countdown: Option<Countdown>,
    flash_until: Option<std::time::Instant>,
    gallery: Vec<PathBuf>,
    viewing: Option<PathBuf>,
    status: String,
    dirty: bool,
}

fn booth_dir() -> PathBuf {
    markhor_core::home_dir()
        .join("Pictures")
        .join("Photo Booth")
}

impl App {
    fn has_source(&self) -> bool {
        self.demo || self.capture.is_some()
    }

    fn start_camera(&mut self) {
        self.capture = None;
        self.camera_error = None;
        if self.demo {
            return;
        }
        if self.devices.is_empty() {
            self.status = "No camera found. Connect a webcam, or try the demo test pattern.".into();
            return;
        }
        if !camera::ffmpeg_available() {
            self.camera_error =
                Some("ffmpeg is not installed — Photo Booth needs it to read the camera.".into());
            self.status = self.camera_error.clone().unwrap();
            return;
        }
        let device = self.devices[self.device_index % self.devices.len()].clone();
        match camera::start_capture(&device) {
            Ok(cap) => {
                self.capture = Some(cap);
                self.capture_started = Some(std::time::Instant::now());
                self.status = format!(
                    "Camera {} — pick an effect and press the shutter.",
                    device.display()
                );
            }
            Err(e) => {
                self.camera_error = Some(format!("Could not open {}: {e}", device.display()));
                self.status = self.camera_error.clone().unwrap();
            }
        }
    }

    fn refresh_gallery(&mut self) {
        let mut shots: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
        if let Ok(rd) = std::fs::read_dir(booth_dir()) {
            for entry in rd.flatten() {
                let path = entry.path();
                if path.extension().map(|e| e == "png").unwrap_or(false) {
                    let mtime = entry
                        .metadata()
                        .and_then(|md| md.modified())
                        .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                    shots.push((mtime, path));
                }
            }
        }
        shots.sort_by(|a, b| b.0.cmp(&a.0));
        self.gallery = shots.into_iter().take(60).map(|(_, p)| p).collect();
    }

    fn effected(&self) -> Option<Frame> {
        self.frame.as_ref().map(|f| apply_effect(f, self.effect))
    }

    fn shutter(&mut self) {
        if self.countdown.is_some() || !self.has_source() {
            return;
        }
        self.viewing = None;
        self.countdown = Some(Countdown {
            deadline: std::time::Instant::now() + std::time::Duration::from_secs(3),
            shots: Vec::new(),
        });
        self.status = match self.mode {
            Mode::Single => "Get ready…".into(),
            Mode::Strip => "Strip mode: 4 shots, get ready…".into(),
        };
        self.dirty = true;
    }

    fn take_shot(&mut self, mut shots: Vec<Frame>) {
        let Some(frame) = self.effected() else {
            self.countdown = None;
            self.status = "No frame to capture yet.".into();
            self.dirty = true;
            return;
        };
        self.flash_until = Some(std::time::Instant::now() + std::time::Duration::from_millis(220));
        let stamp = markhor_appkit::now_local();
        let base = format!(
            "Photo Booth {}-{:02}-{:02} {:02}.{:02}.{:02}",
            stamp.date.y, stamp.date.m, stamp.date.d, stamp.h, stamp.mi, stamp.s
        );
        match self.mode {
            Mode::Single => {
                let path = booth_dir().join(format!("{base}.png"));
                self.status = match camera::save_png(&frame, &path) {
                    Ok(()) => format!("Saved Pictures/Photo Booth/{base}.png"),
                    Err(e) => format!("Could not save the photo: {e}"),
                };
                println!("PHOTOBOOTH_SAVED {}", path.display());
                self.countdown = None;
                self.refresh_gallery();
                self.viewing = Some(path);
            }
            Mode::Strip => {
                shots.push(frame);
                if shots.len() < 4 {
                    self.status = format!("Shot {} of 4 — next one coming…", shots.len());
                    self.countdown = Some(Countdown {
                        deadline: std::time::Instant::now() + std::time::Duration::from_secs(2),
                        shots,
                    });
                } else {
                    let strip = camera::compose_strip(&shots);
                    let path = booth_dir().join(format!("{base} strip.png"));
                    self.status = match camera::save_png(&strip, &path) {
                        Ok(()) => format!("Strip saved to Pictures/Photo Booth/{base} strip.png"),
                        Err(e) => format!("Could not save the strip: {e}"),
                    };
                    println!("PHOTOBOOTH_SAVED {}", path.display());
                    self.countdown = None;
                    self.refresh_gallery();
                    self.viewing = Some(path);
                }
            }
        }
        self.dirty = true;
    }

    fn act(&mut self, action: &str) {
        match action {
            "shutter" => self.shutter(),
            "mode:single" => {
                self.mode = Mode::Single;
                self.dirty = true;
            }
            "mode:strip" => {
                self.mode = Mode::Strip;
                self.dirty = true;
            }
            "demo:on" => {
                self.demo = true;
                self.capture = None;
                self.viewing = None;
                self.status =
                    "Demo mode: generated test pattern — this is not a camera image.".into();
                self.dirty = true;
            }
            "demo:off" => {
                self.demo = false;
                self.frame = None;
                self.start_camera();
                self.dirty = true;
            }
            "camera:next" => {
                if !self.devices.is_empty() {
                    self.device_index = (self.device_index + 1) % self.devices.len();
                    self.frame = None;
                    self.start_camera();
                }
                self.dirty = true;
            }
            "camera:retry" => {
                self.devices = camera::video_devices();
                self.frame = None;
                self.start_camera();
                self.dirty = true;
            }
            "view:back" => {
                self.viewing = None;
                self.dirty = true;
            }
            a if a.starts_with("effect:") => {
                if let Ok(i) = a[7..].parse::<usize>() {
                    if let Some(effect) = Effect::ALL.get(i) {
                        self.effect = *effect;
                        self.status = format!("Effect: {}", effect.name());
                    }
                }
                self.dirty = true;
            }
            a if a.starts_with("gallery:") => {
                if let Ok(i) = a[8..].parse::<usize>() {
                    if let Some(path) = self.gallery.get(i) {
                        self.viewing = Some(path.clone());
                        self.status = path
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default();
                    }
                }
                self.dirty = true;
            }
            _ => {}
        }
    }

    fn poll_frames(&mut self) {
        if self.demo {
            self.tick += 1;
            self.frame = Some(test_pattern(camera::FRAME_W, camera::FRAME_H, self.tick));
            self.dirty = true;
        } else if let Some(cap) = &self.capture {
            let mut latest = None;
            loop {
                match cap.frames.try_recv() {
                    Ok(frame) => latest = Some(frame),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        // ffmpeg exited: device busy, unplugged,
                        // or an unsupported mode. Say so.
                        if self.frame.is_none() {
                            self.camera_error = Some(format!(
                                "The camera {} could not be read (busy or unsupported).",
                                cap.device.display()
                            ));
                        } else {
                            self.camera_error = Some("The camera stopped sending frames.".into());
                        }
                        self.status = self.camera_error.clone().unwrap();
                        self.capture = None;
                        self.dirty = true;
                        break;
                    }
                }
            }
            if let Some(frame) = latest {
                self.frame = Some(frame);
                self.dirty = true;
            } else if self.frame.is_none() {
                if let Some(started) = self.capture_started {
                    if started.elapsed() > std::time::Duration::from_secs(4) {
                        self.camera_error = Some(
                            "The camera is not sending frames — it may be in use by another app."
                                .into(),
                        );
                        self.status = self.camera_error.clone().unwrap();
                        self.capture = None;
                        self.dirty = true;
                    }
                }
            }
        }
        // Countdown expiry.
        let expired = self
            .countdown
            .as_ref()
            .map(|c| std::time::Instant::now() >= c.deadline)
            .unwrap_or(false);
        if expired {
            let shots = self.countdown.take().map(|c| c.shots).unwrap_or_default();
            self.take_shot(shots);
        } else if self.countdown.is_some() {
            self.dirty = true; // number changes each second
        }
        if let Some(until) = self.flash_until {
            if std::time::Instant::now() >= until {
                self.flash_until = None;
                self.dirty = true;
            }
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
        markhor_appkit::heading_box(&ctx, pad, 14, 200, &m, &t, "Photo Booth");

        // Source label top-right: honest about what is shown.
        let source = if self.demo {
            "Demo test pattern".to_string()
        } else if let Some(cap) = &self.capture {
            cap.device.display().to_string()
        } else if self.devices.is_empty() {
            "No camera".to_string()
        } else {
            "Camera off".to_string()
        };
        markhor_render::draw_text_box(
            &ctx,
            (w - pad - 260) as f64,
            20.0,
            260.0,
            &m.font_family,
            m.small_font_size,
            markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary),
            &source,
            false,
        );

        // Layout bands: preview, effects, controls, gallery.
        let top = 52;
        let gallery_h = 84;
        let controls_h = 64;
        let effects_h = 104;
        let preview_h = (h - top - effects_h - controls_h - gallery_h - 44).max(180);
        let preview_w = w - pad * 2;
        self.draw_preview(&ctx, pad, top, preview_w, preview_h, &m, &t);
        self.draw_effects(&ctx, pad, top + preview_h + 8, preview_w, &m, &t);
        self.draw_controls(
            &ctx,
            pad,
            top + preview_h + effects_h + 8,
            preview_w,
            &m,
            &t,
        );
        self.draw_gallery(&ctx, pad, h - 40 - gallery_h, preview_w, gallery_h, &m, &t);

        markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
        markhor_appkit::draw_status_line(
            &ctx,
            pad as f64,
            (h - markhor_appkit::STATUS_LINE_BOTTOM) as f64,
            (w - pad * 2) as f64,
            &self.status,
            &m,
            &t,
        );
        drop(ctx);
        let mut surf = surf;
        markhor_render::present(&self.conn, self.win, &mut surf, 0, 0);
        self.dirty = false;
    }

    fn draw_preview(
        &mut self,
        ctx: &cairo::Context,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        m: &markhor_theme::Metrics,
        t: &markhor_theme::Theme,
    ) {
        // Dark stage, rounded.
        markhor_render::fill_rounded(
            ctx,
            x as f64,
            y as f64,
            w as f64,
            h as f64,
            m.card_radius,
            Rgba::rgb("#141416"),
        );
        ctx.save().unwrap();
        markhor_render::rounded_rect(ctx, x as f64, y as f64, w as f64, h as f64, m.card_radius);
        ctx.clip();

        if let Some(path) = self.viewing.clone() {
            if let Some(img) = markhor_render::load_image_surface(&path) {
                draw_surface_contain(ctx, &img, x as f64, y as f64, w as f64, h as f64);
            }
        } else if let Some(frame) = self.effected() {
            let surf = camera::frame_surface(&frame);
            draw_surface_contain(ctx, &surf, x as f64, y as f64, w as f64, h as f64);
        } else {
            // Honest no-camera state.
            let cx = x as f64 + w as f64 / 2.0;
            let cy = y as f64 + h as f64 / 2.0 - 34.0;
            draw_camera_glyph(ctx, cx, cy, 54.0, Rgba::rgb("#8e8e93"), true);
            let title = if self.camera_error.is_some() {
                "Camera unavailable"
            } else {
                "No camera found"
            };
            markhor_render::draw_text_box(
                ctx,
                x as f64 + 40.0,
                cy + 44.0,
                (w - 80) as f64,
                &m.font_family,
                m.heading_font_size,
                markhor_render::Weight::Bold,
                Rgba::rgb("#f5f5f7"),
                title,
                true,
            );
            let hint = self.camera_error.clone().unwrap_or_else(|| {
                "Connect a USB webcam and press Retry, or explore with the demo test pattern."
                    .into()
            });
            markhor_render::draw_text_box(
                ctx,
                x as f64 + 60.0,
                cy + 72.0,
                (w - 120) as f64,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Normal,
                Rgba::rgb("#aeaeb2"),
                &hint,
                true,
            );
        }

        // Demo badge: never let the pattern pass as a camera.
        if self.demo && self.viewing.is_none() {
            let label = "DEMO — test pattern, not a camera";
            let tw = markhor_render::text_size(
                ctx,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Bold,
                label,
            )
            .0;
            markhor_render::fill_rounded(
                ctx,
                x as f64 + 12.0,
                y as f64 + 12.0,
                tw + 24.0,
                28.0,
                14.0,
                Rgba::rgb("#ff9500"),
            );
            markhor_render::draw_text_box_vcenter(
                ctx,
                x as f64 + 24.0,
                y as f64 + 12.0,
                tw + 4.0,
                28.0,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Bold,
                Rgba::rgb("#1d1d1f"),
                label,
                false,
            );
        }

        // Countdown number.
        if let Some(countdown) = &self.countdown {
            let remain = countdown
                .deadline
                .saturating_duration_since(std::time::Instant::now())
                .as_secs_f64();
            let n = remain.ceil() as i32;
            if n >= 1 {
                markhor_render::set(ctx, Rgba(0.0, 0.0, 0.0, 0.35));
                ctx.rectangle(x as f64, y as f64, w as f64, h as f64);
                let _ = ctx.fill();
                markhor_render::draw_text_box_vcenter(
                    ctx,
                    x as f64,
                    y as f64,
                    w as f64,
                    h as f64,
                    &m.font_family,
                    120.0,
                    markhor_render::Weight::Bold,
                    Rgba::rgb("#ffffff"),
                    &n.to_string(),
                    true,
                );
            }
        }
        // Shutter flash.
        if self.flash_until.is_some() {
            markhor_render::set(ctx, Rgba(1.0, 1.0, 1.0, 0.85));
            ctx.rectangle(x as f64, y as f64, w as f64, h as f64);
            let _ = ctx.fill();
        }
        ctx.restore().unwrap();

        if self.viewing.is_some() {
            let label = "Back to camera";
            let bw = markhor_appkit::button_width(ctx, label, m);
            markhor_appkit::button_state(
                ctx,
                &mut self.hits,
                x + w - bw - 12,
                y + 12,
                bw,
                label,
                false,
                "view:back",
                markhor_appkit::ControlState::default(),
                m,
                t,
            );
        }
    }

    fn draw_effects(
        &mut self,
        ctx: &cairo::Context,
        x: i32,
        y: i32,
        w: i32,
        m: &markhor_theme::Metrics,
        t: &markhor_theme::Theme,
    ) {
        // Live effect thumbnails from the current frame
        // (downscaled once, each effect applied to the small
        // copy — cheap enough per redraw).
        let thumb_w = ((w - 4 * 12) / 5).min(176);
        let thumb_h = 72;
        let total = thumb_w * 5 + 12 * 4;
        let mut tx = x + (w - total).max(0) / 2;
        let small = self.frame.as_ref().map(|f| camera::scale_to_width(f, 176));
        for (i, effect) in Effect::ALL.iter().enumerate() {
            let selected = *effect == self.effect;
            ctx.save().unwrap();
            markhor_render::rounded_rect(
                ctx,
                tx as f64,
                y as f64,
                thumb_w as f64,
                thumb_h as f64,
                m.control_radius,
            );
            ctx.clip();
            match &small {
                Some(frame) => {
                    let surf = camera::frame_surface(&apply_effect(frame, *effect));
                    draw_surface_cover(
                        ctx,
                        &surf,
                        tx as f64,
                        y as f64,
                        thumb_w as f64,
                        thumb_h as f64,
                    );
                }
                None => {
                    markhor_render::set(ctx, t.colors.c(&t.colors.surface));
                    ctx.rectangle(tx as f64, y as f64, thumb_w as f64, thumb_h as f64);
                    let _ = ctx.fill();
                }
            }
            ctx.restore().unwrap();
            if selected {
                let (fill, _) = t.colors.accent_pair();
                markhor_render::stroke_rounded(
                    ctx,
                    tx as f64 + 1.0,
                    y as f64 + 1.0,
                    thumb_w as f64 - 2.0,
                    thumb_h as f64 - 2.0,
                    m.control_radius,
                    fill,
                    2.5,
                );
            }
            markhor_render::draw_text_box(
                ctx,
                tx as f64,
                (y + thumb_h + 4) as f64,
                thumb_w as f64,
                &m.font_family,
                m.small_font_size,
                if selected {
                    markhor_render::Weight::Bold
                } else {
                    markhor_render::Weight::Normal
                },
                t.colors.c(&t.colors.text),
                effect.name(),
                true,
            );
            self.hits
                .push(tx, y, thumb_w, thumb_h + 20, &format!("effect:{i}"));
            tx += thumb_w + 12;
        }
    }

    fn draw_controls(
        &mut self,
        ctx: &cairo::Context,
        x: i32,
        y: i32,
        w: i32,
        m: &markhor_theme::Metrics,
        t: &markhor_theme::Theme,
    ) {
        // Mode segmented (left).
        let widths = [92, 92];
        let rects = markhor_appkit::draw_segmented(
            ctx,
            x,
            y + 14,
            32,
            &widths,
            &["Single", "Strip ×4"],
            if self.mode == Mode::Single { 0 } else { 1 },
            m.font_size,
            None,
            m,
            t,
        );
        self.hits.push(
            rects[0].0,
            rects[0].1,
            rects[0].2,
            rects[0].3,
            "mode:single",
        );
        self.hits
            .push(rects[1].0, rects[1].1, rects[1].2, rects[1].3, "mode:strip");

        // Shutter: big ring button, centre (macOS style).
        let cx = x as f64 + w as f64 / 2.0;
        let cy = y as f64 + 30.0;
        let enabled = self.has_source() && self.countdown.is_none();
        let ring = if enabled {
            Rgba::rgb("#ff3b30")
        } else {
            t.colors.c(&t.colors.text_secondary).with_alpha(0.4)
        };
        ctx.new_path();
        markhor_render::set(ctx, ring);
        ctx.set_line_width(3.5);
        ctx.arc(cx, cy, 26.0, 0.0, 6.2832);
        let _ = ctx.stroke();
        markhor_render::set(ctx, ring);
        ctx.arc(cx, cy, 19.0, 0.0, 6.2832);
        let _ = ctx.fill();
        if enabled {
            self.hits
                .push((cx - 28.0) as i32, (cy - 28.0) as i32, 56, 56, "shutter");
        } else {
            self.hits
                .push_disabled((cx - 28.0) as i32, (cy - 28.0) as i32, 56, 56, "shutter");
        }

        // Right cluster: demo toggle / retry / switch camera.
        let mut rx = x + w;
        let mut right_button = |app: &mut App, label: &str, action: &str| {
            let bw = markhor_appkit::button_width(ctx, label, m);
            rx -= bw;
            markhor_appkit::button_state(
                ctx,
                &mut app.hits,
                rx,
                y + 14,
                bw,
                label,
                false,
                action,
                markhor_appkit::ControlState::default(),
                m,
                t,
            );
            rx -= 8;
        };
        if self.demo {
            right_button(self, "Use camera", "demo:off");
        } else {
            right_button(self, "Demo pattern", "demo:on");
            if self.devices.len() > 1 {
                right_button(self, "Switch camera", "camera:next");
            }
            if self.capture.is_none() {
                right_button(self, "Retry camera", "camera:retry");
            }
        }
    }

    fn draw_gallery(
        &mut self,
        ctx: &cairo::Context,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        m: &markhor_theme::Metrics,
        t: &markhor_theme::Theme,
    ) {
        markhor_appkit::draw_section_header(
            ctx,
            x as f64,
            y as f64,
            w as f64,
            "Gallery — Pictures/Photo Booth",
            m,
            t,
        );
        let thumb_h = h - 26;
        let thumb_w = thumb_h * 4 / 3;
        if self.gallery.is_empty() {
            markhor_render::draw_text_box_vcenter(
                ctx,
                x as f64,
                (y + 22) as f64,
                w as f64,
                thumb_h as f64,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                "No photos yet — your shots will appear here.",
                false,
            );
            return;
        }
        let mut tx = x;
        for (i, path) in self.gallery.iter().enumerate() {
            if tx + thumb_w > x + w {
                break;
            }
            ctx.save().unwrap();
            markhor_render::rounded_rect(
                ctx,
                tx as f64,
                (y + 22) as f64,
                thumb_w as f64,
                thumb_h as f64,
                m.control_radius,
            );
            ctx.clip();
            if let Some(img) = markhor_appkit::load_image_cached(path, thumb_w.max(thumb_h)) {
                draw_surface_cover(
                    ctx,
                    &img,
                    tx as f64,
                    (y + 22) as f64,
                    thumb_w as f64,
                    thumb_h as f64,
                );
            } else {
                markhor_render::set(ctx, t.colors.c(&t.colors.surface));
                ctx.rectangle(tx as f64, (y + 22) as f64, thumb_w as f64, thumb_h as f64);
                let _ = ctx.fill();
            }
            ctx.restore().unwrap();
            if self.viewing.as_ref() == Some(path) {
                let (fill, _) = t.colors.accent_pair();
                markhor_render::stroke_rounded(
                    ctx,
                    tx as f64 + 1.0,
                    (y + 23) as f64,
                    thumb_w as f64 - 2.0,
                    thumb_h as f64 - 2.0,
                    m.control_radius,
                    fill,
                    2.5,
                );
            }
            self.hits
                .push(tx, y + 22, thumb_w, thumb_h, &format!("gallery:{i}"));
            tx += thumb_w + 10;
        }
    }
}

fn draw_surface_contain(
    ctx: &cairo::Context,
    surf: &cairo::ImageSurface,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) {
    let (iw, ih) = (surf.width() as f64, surf.height() as f64);
    if iw <= 0.0 || ih <= 0.0 {
        return;
    }
    let scale = (w / iw).min(h / ih);
    let dw = iw * scale;
    let dh = ih * scale;
    ctx.save().unwrap();
    ctx.translate(x + (w - dw) / 2.0, y + (h - dh) / 2.0);
    ctx.scale(scale, scale);
    let _ = ctx.set_source_surface(surf, 0.0, 0.0);
    ctx.source().set_filter(cairo::Filter::Bilinear);
    let _ = ctx.paint();
    ctx.restore().unwrap();
}

fn draw_surface_cover(
    ctx: &cairo::Context,
    surf: &cairo::ImageSurface,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) {
    let (iw, ih) = (surf.width() as f64, surf.height() as f64);
    if iw <= 0.0 || ih <= 0.0 {
        return;
    }
    let scale = (w / iw).max(h / ih);
    let dw = iw * scale;
    let dh = ih * scale;
    ctx.save().unwrap();
    ctx.translate(x + (w - dw) / 2.0, y + (h - dh) / 2.0);
    ctx.scale(scale, scale);
    let _ = ctx.set_source_surface(surf, 0.0, 0.0);
    ctx.source().set_filter(cairo::Filter::Bilinear);
    let _ = ctx.paint();
    ctx.restore().unwrap();
}

/// Camera glyph; `slashed` adds the no-camera diagonal.
fn draw_camera_glyph(ctx: &cairo::Context, cx: f64, cy: f64, size: f64, ink: Rgba, slashed: bool) {
    let s = size / 100.0;
    ctx.new_path();
    markhor_render::set(ctx, ink);
    ctx.set_line_width(4.0 * s + 1.0);
    ctx.set_line_cap(cairo::LineCap::Round);
    ctx.set_line_join(cairo::LineJoin::Round);
    // Body + top bump.
    markhor_render::stroke_rounded(
        ctx,
        cx - 46.0 * s,
        cy - 26.0 * s,
        92.0 * s,
        62.0 * s,
        12.0 * s,
        ink,
        4.0 * s + 1.0,
    );
    ctx.move_to(cx - 18.0 * s, cy - 26.0 * s);
    ctx.line_to(cx - 10.0 * s, cy - 40.0 * s);
    ctx.line_to(cx + 10.0 * s, cy - 40.0 * s);
    ctx.line_to(cx + 18.0 * s, cy - 26.0 * s);
    let _ = ctx.stroke();
    // Lens.
    ctx.arc(cx, cy + 5.0 * s, 17.0 * s, 0.0, 6.2832);
    let _ = ctx.stroke();
    ctx.arc(cx, cy + 5.0 * s, 6.0 * s, 0.0, 6.2832);
    let _ = ctx.fill();
    if slashed {
        ctx.move_to(cx - 52.0 * s, cy + 42.0 * s);
        ctx.line_to(cx + 52.0 * s, cy - 46.0 * s);
        let _ = ctx.stroke();
    }
}

fn seed_gallery() {
    // Screenshot seed: demo shots with each effect so the
    // gallery strip is populated in a fresh HOME.
    let dir = booth_dir();
    let _ = std::fs::create_dir_all(&dir);
    for (i, effect) in Effect::ALL.iter().enumerate() {
        let frame = apply_effect(
            &test_pattern(camera::FRAME_W, camera::FRAME_H, (i as u64) * 17 + 5),
            *effect,
        );
        let path = dir.join(format!("Photo Booth demo {}.png", effect.name()));
        if !path.exists() {
            let _ = camera::save_png(&frame, &path);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("Usage: markhor-photobooth [--seed] [--demo]");
        return;
    }
    let seed =
        args.iter().any(|a| a == "--seed") || std::env::var("MARKHOR_PHOTOBOOTH_SEED").is_ok();
    let demo = seed
        || args.iter().any(|a| a == "--demo")
        || std::env::var("MARKHOR_PHOTOBOOTH_DEMO").is_ok();
    if seed {
        seed_gallery();
    }
    let (conn, win, w, h) = markhor_appkit::open_window_sized(
        "markhor-photobooth",
        "Photo Booth",
        "MARKHOR_PHOTOBOOTH_GEOMETRY",
        (170, 50, 980, 760),
        markhor_appkit::WindowSize {
            min: (820, 640),
            max: None,
        },
    );
    let mut app = App {
        conn,
        win,
        w,
        h,
        theme: LiveTheme::new(),
        hits: Hits::default(),
        tracker: markhor_appkit::HoverTracker::new(),
        devices: camera::video_devices(),
        device_index: 0,
        capture: None,
        capture_started: None,
        camera_error: None,
        demo,
        tick: 0,
        frame: None,
        effect: Effect::None,
        mode: Mode::Single,
        countdown: None,
        flash_until: None,
        gallery: Vec::new(),
        viewing: None,
        status: String::new(),
        dirty: true,
    };
    app.refresh_gallery();
    if demo {
        app.status = "Demo mode: generated test pattern — this is not a camera image.".into();
    } else {
        app.start_camera();
    }
    let menubar: markhor_appkit::appmenu::Menus = vec![
        (
            "Photo".into(),
            vec![
                ("Take Photo".into(), "shutter".into()),
                ("Single".into(), "mode:single".into()),
                ("Strip ×4".into(), "mode:strip".into()),
            ],
        ),
        (
            "Camera".into(),
            vec![
                ("Retry Camera".into(), "camera:retry".into()),
                ("Switch Camera".into(), "camera:next".into()),
                ("Demo Test Pattern".into(), "demo:on".into()),
                ("Use Camera".into(), "demo:off".into()),
            ],
        ),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    println!(
        "PHOTOBOOTH_READY devices={} demo={} gallery={}",
        app.devices.len(),
        app.demo,
        app.gallery.len()
    );
    markhor_core::log("markhor-photobooth", "PHOTOBOOTH_READY");
    app.draw();
    loop {
        if app.theme.poll() {
            app.dirty = true;
        }
        app.poll_frames();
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
                    if e.detail == 1 {
                        if let Some(action) = app.hits.at(e.event_x as i32, e.event_y as i32) {
                            app.act(&action);
                        }
                    }
                }
                Event::KeyPress(e) => {
                    if let Some(fk) = app
                        .tracker
                        .focus_key(&app.hits, e.detail, u16::from(e.state))
                    {
                        match fk {
                            markhor_appkit::FocusKey::Moved(a, _) => {
                                println!("PHOTOBOOTH_FOCUS {}", a);
                            }
                            markhor_appkit::FocusKey::Activate(a) => app.act(&a),
                        }
                        app.dirty = true;
                    } else if let Some(key) =
                        markhor_appkit::decode_key(e.detail, u16::from(e.state))
                    {
                        match key {
                            Key::Char(' ') | Key::Enter => app.shutter(),
                            Key::Escape => {
                                app.countdown = None;
                                app.viewing = None;
                                app.dirty = true;
                            }
                            Key::Char(c) if ('1'..='5').contains(&c) => {
                                app.act(&format!("effect:{}", c as u32 - '1' as u32));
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
        std::thread::sleep(std::time::Duration::from_millis(33));
    }
}
