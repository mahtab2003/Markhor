// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-notify — the notification daemon. Owns org.freedesktop.Notifications
//! on the session bus (so a real `notify-send` works), records history to
//! disk, DRAWS stacked banner windows top-right (5 s expiry, click to
//! dismiss — a daemon that only records is a failure), and provides the
//! Notice Center panel (history + Clear All) toggled from the panel
//! clock or `markhor-notify gui`.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;

use markhor_theme::LiveTheme;

type Conn = markhor_x11::Conn;

/// v0.0.19 entrance motion: shared markhor_appkit::Entrance on
/// markhor-theme split duration tokens (0/instant under Reduce Motion).
use markhor_appkit::Entrance;

/// (alpha, offset) for this frame. Reduce Motion is read live
/// from the current metrics, so toggling it mid-entrance (live
/// theme reload) settles the surface instantly.
fn entrance_frame(e: Option<&Entrance>, m: &markhor_theme::Metrics) -> (f64, f64) {
    match e {
        Some(e) if !m.reduce_motion => (e.alpha(), e.offset(m)),
        _ => (1.0, 0.0),
    }
}

fn entrance_active(e: Option<&Entrance>, m: &markhor_theme::Metrics) -> bool {
    !m.reduce_motion && e.map(|e| !e.done()).unwrap_or(false)
}

/// v0.0.67 Notice Center scrollbar geometry, shared by
/// painting and the press hit-test so they can never disagree
/// (the markhor-player v0.0.66 pattern). The thumb was
/// affordance-only before: wheel was the only way to scroll
/// the Center, unlike macOS and unlike Files/Photos/Player
/// after v0.0.65/v0.0.66. Row units throughout: `visible`
/// rows on screen of `total`, scrolled `off` rows.
struct CenterScrollbar {
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    max_off: usize,
}

fn center_scrollbar(h: i32, total: usize, visible: usize, off: usize) -> Option<CenterScrollbar> {
    if visible == 0 || total <= visible {
        return None;
    }
    let max_off = total - visible;
    let track_y = 74;
    let track_h = (h - 90).max(0);
    if track_h <= 0 {
        return None;
    }
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        track_y, track_h, visible as i32, max_off as i32, off.min(max_off) as i32);
    // Thumb painted 6 px wide at the panel's right edge
    // (x = 380 - 10), as since v0.0.8.
    Some(CenterScrollbar { track_x: 380 - 10, track_y, track_h, thumb_y, thumb_h, max_off })
}

/// v0.0.67 scrollbar thumb drag: row offset for a pointer
/// that grabbed the thumb `grab_offset` px below its top.
/// Delegates to the shared appkit math (v0.0.65) in row
/// units, so the grab offset is preserved (no jump; a plain
/// click on the thumb changes nothing) and the thumb tracks
/// the pointer 1:1. Pure.
fn center_sb_drag_offset(pointer_y: i32, grab_offset: i32, track_y: i32, track_h: i32, thumb_h: i32, max_off: usize) -> usize {
    markhor_appkit::scrollbar_drag_scroll(pointer_y, grab_offset, track_y, track_h, thumb_h, max_off as i32).max(0) as usize
}

/// v0.0.67 scrollbar track click (the scrollbar_click
/// token): "position" jumps proportionally, "page" pages one
/// visible screen of rows towards the click. Shared appkit
/// math in row units. Pure.
fn center_sb_click_offset(y: i32, track_y: i32, track_h: i32, current: usize, max_off: usize, page_rows: usize, position: bool) -> usize {
    markhor_appkit::scrollbar_click_scroll(y, track_y, track_h, current as i32, max_off as i32, page_rows as i32, position).max(0) as usize
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct Notif {
    id: u32,
    app: String,
    summary: String,
    body: String,
    icon: String,
    time: String,
}

enum Msg {
    New(Notif, i32), // notif, expire ms (-1 default)
    Close(u32),
    ToggleCenter,
    ClearHistory,
}

/// One live banner window (v0.0.38: named fields + its own
/// retained scene; was a 7-tuple).
struct Banner {
    id: u32,
    win: Window,
    shown: std::time::Instant,
    expire_ms: i32,
    height: i32,
    truncated: bool,
    entrance: Entrance,
    scene: markhor_render::scene::Scene,
    exposes: u32,
    prev_alpha: f64,
}

struct Daemon {
    conn: Conn,
    screen: usize,
    root: Window,
    atoms: markhor_x11::Atoms,
    visual: Visualid,
    colormap: Colormap,
    theme: LiveTheme,
    icons: markhor_render::IconCache,
    history: Vec<Notif>,
    banners: Vec<Banner>,
    center: Option<Window>,
    /// Notice Center scroll offset in items (v0.0.8 scroll
    /// tokens drive the wheel behaviour here too).
    center_scroll: usize,
    center_last_scroll: std::time::Instant,
    /// v0.0.67 Center scrollbar thumb drag in progress:
    /// (grab offset within the thumb, track_y, track_h,
    /// thumb_h) captured at press.
    center_sb_drag: Option<(i32, i32, i32, i32)>,
    /// Frosted backdrop snapshot for the Notice Center
    /// (v0.0.7), taken just before the panel is created.
    center_bg: Option<cairo::ImageSurface>,
    /// v0.0.38: retained Notice Center scene + frost
    /// snapshot generation + expose count (uncover re-present).
    center_scene: markhor_render::scene::Scene,
    center_bg_gen: u64,
    center_exposes: u32,
    /// Item P8: popup epoch set when the Center opens + grab state.
    center_epoch: u32,
    center_grabbed: bool,
    epoch_atom: Atom,
    tx: Sender<Msg>,
}

fn history_path() -> std::path::PathBuf {
    markhor_core::data_dir().join("notifications.json")
}

fn load_history() -> Vec<Notif> {
    std::fs::read_to_string(history_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save_history(h: &[Notif]) {
    if let Ok(text) = serde_json::to_string_pretty(h) {
        let _ = std::fs::write(history_path(), text);
    }
}

fn dnd() -> bool {
    // v0.0.232: manual Do Not Disturb OR the Focus
    // schedule (Settings -> Focus writes
    // focus_schedule_enabled/start/end minutes in
    // notify.toml; the window math is markhor-core's, shared
    // with Settings' "active now" line).
    let v = markhor_core::read_toml_json(&markhor_core::config_file("notify.toml"));
    if v.get("dnd").and_then(|x| x.as_bool()).unwrap_or(false) {
        return true;
    }
    let enabled = v.get("focus_schedule_enabled")
        .and_then(|x| x.as_bool()).unwrap_or(false);
    if !enabled {
        return false;
    }
    let start = v.get("focus_start_minutes")
        .and_then(|x| x.as_i64()).unwrap_or(22 * 60);
    let end = v.get("focus_end_minutes")
        .and_then(|x| x.as_i64()).unwrap_or(7 * 60);
    markhor_core::local_minutes()
        .map(|m| markhor_core::focus_schedule_active(true, start, end, m))
        .unwrap_or(false)
}

/// Per-app notification switches (v0.0.9): Settings → Notifications
/// writes `disabled_apps` in notify.toml; a disabled app's
/// notifications are dropped entirely (no banner, no history) —
/// the macOS "notifications off for this app" behaviour.
fn app_disabled(app: &str) -> bool {
    markhor_core::read_toml_json(&markhor_core::config_file("notify.toml"))
        .get("disabled_apps")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().any(|x| x.as_str() == Some(app)))
        .unwrap_or(false)
}

/// v0.0.99: merge an app name into the seen-apps list.
/// Audit: record_seen_app sorted then truncate(50), so the
/// alphabetically-last app was dropped on every write — a
/// 51st notifying app never reached Settings →
/// Notifications and its per-app switch was unreachable
/// (the Settings list itself scrolls since v0.0.94, and
/// its reader has no cap). Now every seen app is retained,
/// sorted and deduped as before. (The notification
/// history cap is separate and intentional: oldest-first
/// FIFO at 50 entries.)
fn seen_apps_with(mut list: Vec<String>, app: &str) -> Option<Vec<String>> {
    if app.is_empty() || list.iter().any(|a| a == app) {
        return None;
    }
    list.push(app.to_string());
    list.sort();
    Some(list)
}

/// Record an app name in the seen-apps store Settings lists
/// (data dir notify-apps.json, deduped, sorted, uncapped).
fn record_seen_app(app: &str) {
    let path = markhor_core::data_dir().join("notify-apps.json");
    let list: Vec<String> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<String>>(&t).ok())
        .unwrap_or_default();
    if let Some(list) = seen_apps_with(list, app) {
        let _ = std::fs::write(&path, serde_json::Value::from(list).to_string());
    }
}

impl Daemon {
    /// Item P1: the live popup margin for banners — 0 under
    /// comp-off, where an ARGB margin renders as a black box.
    fn mg(&self) -> i32 {
        markhor_render::popup_margin_live(&self.theme.metrics, markhor_x11::comp_off(&self.conn, self.root))
    }

    /// v0.0.16: banner height fits the wrapped body (max 5
    /// lines) instead of ellipsising long error text into a
    /// fixed 84 px card mid-word. Short banners keep 84 px.
    /// Returns (height, truncated_beyond_cap).
    fn banner_height(&self, n: &Notif) -> (i32, bool) {
        if n.body.is_empty() {
            return (84, false);
        }
        let m = &self.theme.metrics;
        let mut surf = markhor_render::new_surface(4, 4);
        let ctx = cairo::Context::new(&surf).unwrap();
        let text_w = m.banner_width as f64 - 62.0 - 14.0;
        let (bh, _lines, truncated) = markhor_render::wrapped_text_height(
            &ctx, text_w, &m.font_family, m.small_font_size + 1.0,
            markhor_render::Weight::Normal, &n.body, 5,
        );
        drop(ctx);
        let _ = &mut surf;
        // App line + summary occupy the top 42 px; 12 px bottom pad.
        (((42.0 + bh + 12.0).ceil() as i32).clamp(84, 220), truncated)
    }

    fn banner_geom(&self, idx: usize) -> (i32, i32, i32, i32) {
        let (sw, _) = markhor_x11::screen_size(&self.conn, self.screen);
        let m = &self.theme.metrics;
        let w = m.banner_width;
        let h = self.banners.get(idx).map(|b| b.height).unwrap_or(84);
        let x = sw as i32 - w - 12;
        let mut y = m.panel_height + 12;
        for b in self.banners.iter().take(idx) {
            y += b.height + 10;
        }
        (x, y, w, h)
    }

    fn show_banner(&mut self, n: &Notif, expire_ms: i32) {
        if dnd() {
            return;
        }
        let idx = self.banners.len();
        let (bh, truncated) = self.banner_height(n);
        let (x, y, w, _) = self.banner_geom(idx);
        let h = bh;
        // Item K1: window = card + popup margin; the card keeps
        // its screen position, the shadow gets room to render.
        let mg = self.mg();
        // v0.0.151: comp-off surface background pixel.
        let win = match markhor_x11::create_argb_window_bg(
            &self.conn,
            self.screen,
            self.root,
            (x - mg) as i16,
            (y - mg) as i16,
            (w + 2 * mg) as u16,
            (h + 2 * mg) as u16,
            self.visual,
            self.colormap,
            EventMask::BUTTON_PRESS | EventMask::EXPOSURE,
            true,
            if mg == 0 { 0xff00_0000 | self.theme.theme.colors.surface_pixel() } else { 0 },
        ) {
            Ok(w) => w,
            Err(_) => return,
        };
        let _ = self.conn.change_property32(
            PropMode::REPLACE,
            win,
            self.atoms.net_wm_window_type,
            AtomEnum::ATOM,
            &[self.atoms.net_wm_window_type_notification],
        );
        let _ = self.conn.map_window(win);
        // Banners share the top-right corner with the desktop
        // widgets; a widget rebuild racing a login-time alarm
        // (session checker, v0.0.23) could stack over the banner
        // and hide it. Raise explicitly — banners are topmost.
        let _ = self.conn.configure_window(
            win,
            &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
        );
        let entrance = Entrance::new_perf(&self.theme.metrics, markhor_theme::MotionKind::Banner, self.theme.metrics.reduced_performance(markhor_x11::comp_off(&self.conn, self.root)));
        println!("ENTRANCE kind=banner dur_ms={}", entrance.duration_ms());
        self.banners.push(Banner {
            id: n.id,
            win,
            shown: std::time::Instant::now(),
            expire_ms: if expire_ms <= 0 { 5000 } else { expire_ms },
            height: h,
            truncated,
            entrance,
            scene: markhor_render::scene::Scene::new(),
            exposes: 0,
            prev_alpha: 1.0,
        });
        println!("BANNER_SHOWN id={} height={} truncated={}", n.id, h, truncated);
        // v0.0.231: alert sound (Settings → Sound,
        // sound.toml alert_sound + bell). Played via
        // paplay when set; absent = silent as before.
        {
            let sv = markhor_core::read_toml_json(
                &markhor_core::config_file("sound.toml"));
            let bell = sv.get("bell").and_then(|v| v.as_bool())
                .unwrap_or(true);
            let alert = sv.get("alert_sound")
                .and_then(|v| v.as_str()).unwrap_or("");
            if bell && !alert.is_empty()
                && !alert.contains('/')
            {
                let home = std::env::var("HOME").unwrap_or_default();
                let path = [
                    format!("/usr/share/sounds/freedesktop/stereo/{}", alert),
                    format!("{}/.local/share/sounds/freedesktop/stereo/{}", home, alert),
                ].into_iter()
                    .find(|p| std::path::Path::new(p).exists())
                    .unwrap_or_default();
                if !path.is_empty() {
                    let _ = std::process::Command::new("paplay")
                        .arg(&path)
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .spawn();
                    println!("ALERT_SOUND played={}", alert);
                }
            }
        }
        self.draw_banner(n.id);
        let _ = self.conn.flush();
    }

    /// Retained-mode banner (v0.0.38): shadow/backdrop node +
    /// card/content node carrying the entrance fade as opacity
    /// and the slide as bounds, so entrance damage is the card
    /// bounds, never the shadow margin (comp-on margin is
    /// 68px/side; the old full-window present per entrance
    /// frame was the presented-Mpx cost). Settled redraws
    /// (expose, theme poll with no change) present 0. Named
    /// deltas: shadow full-strength from frame one, slide
    /// offset rounded to whole pixels, banner text grayscale
    /// AA on the retained raster.
    fn draw_banner(&mut self, id: u32) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let Some(idx) = self.banners.iter().position(|b| b.id == id) else {
            return;
        };
        let (win, bh, entrance) = {
            let b = &self.banners[idx];
            (b.win, b.height, b.entrance.clone())
        };
        let Some(n) = self.history.iter().find(|n| n.id == id).cloned() else {
            return;
        };
        let (bx, by, w, _) = self.banner_geom(idx);
        let h = bh;
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let mg = self.mg();
        let (alpha, dx) = entrance_frame(Some(&entrance), &m);
        // v0.0.53: comp-off instant opaque shaped card.
        let (alpha, dx) = if mg > 0 { (alpha, dx) } else { (1.0, 0.0) };
        if mg == 0 {
            markhor_render::shape_window_rounded(&self.conn, win, 0, 0, w, h, m.banner_radius);
        }
        let dx_i = dx.round() as i32;
        let shadow_version = {
            let mut v = VersionBuilder::new();
            v.u64(self.theme.generation).i32(mg).i32(w).i32(h);
            if mg == 0 {
                // Comp-off backdrop is the wallpaper region
                // behind this banner's current position.
                v.i32(bx).i32(by).str(markhor_theme::desktop_wallpaper_path(&t).as_deref().and_then(|p| p.to_str()).unwrap_or(""));
            }
            v.finish()
        };
        let card_version = {
            let mut v = VersionBuilder::new();
            v.u64(self.theme.generation)
                .str(&t.icon_theme)
                .bool(m.mac_style_icons)
                .str(&n.app)
                .str(&n.summary)
                .str(&n.body)
                .str(&n.icon);
            v.finish()
        };
        let specs = [
            NodeSpec::new(1, Bounds::new(0, 0, w + 2 * mg, h + 2 * mg), shadow_version),
            NodeSpec::new(2, Bounds::new(mg + dx_i, mg, w, h), card_version).with_opacity(alpha),
        ];
        let icons = &mut self.icons;
        let conn = &self.conn;
        let (screen, root) = (self.screen, self.root);
        let use_pc = alpha < 0.999 || self.banners[idx].prev_alpha < 0.999;
        self.banners[idx].prev_alpha = alpha;
        let scene = &mut self.banners[idx].scene;
        let painter = &mut |node, ctx: &cairo::Context, _nw, _nh| {
            if node == 1 {
                if mg > 0 {
                    ctx.translate(mg as f64, mg as f64);
                    markhor_render::draw_shadow(ctx, &m, 4.0, 2.0, (w - 8) as f64, (h - 8) as f64, m.banner_radius);
                }
                return;
            }
            // Card + content, node-local = card coords.
            let mut fo = cairo::FontOptions::new().unwrap();
            fo.set_antialias(cairo::Antialias::Gray);
            ctx.set_font_options(&fo);
            let (ix, iy, iw, ih) = if mg == 0 { (0.0, 0.0, w as f64, h as f64) } else { (4.0, 2.0, (w - 8) as f64, (h - 8) as f64) };
            markhor_render::fill_rounded(ctx, ix, iy, iw, ih, m.banner_radius, t.colors.c(&t.colors.menu_background).with_alpha(if mg == 0 { 1.0 } else { 0.92 }));
            markhor_render::stroke_rounded(ctx, ix, iy, iw, ih, m.banner_radius, t.colors.c(&t.colors.border).with_alpha(0.5), 1.0);
            icons.draw_icon_app(ctx, &n.icon, &n.app, "", 16.0, 16.0, 36.0);
            let text_x = 62.0;
            let app_up = n.app.to_uppercase();
            markhor_render::draw_text_vcenter(ctx, text_x, 4.0, 18.0, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), &app_up);
            markhor_render::draw_text_box_vcenter(ctx, text_x, 20.0, (w as f64) - text_x - 14.0, 20.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &n.summary, false);
            if !n.body.is_empty() {
                markhor_render::draw_text_multiline(
                    ctx, text_x, 42.0, w as f64 - text_x - 14.0,
                    &m.font_family, m.small_font_size + 1.0,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary), &n.body, 5, false,
                );
            }
        };
        if use_pc {
            scene.frame_present_changed(conn, win, w + 2 * mg, h + 2 * mg, &specs, painter, m.repaint_block_px);
        } else {
            scene.frame(conn, win, w + 2 * mg, h + 2 * mg, &specs, painter);
        }
    }

    fn dismiss(&mut self, id: u32, reason: u32) {
        if let Some(pos) = self.banners.iter().position(|b| b.id == id) {
            let win = self.banners.remove(pos).win;
            let _ = self.conn.destroy_window(win);
            // Re-stack remaining banners.
            let rest: Vec<Banner> = self.banners.drain(..).collect();
            let mg = self.mg();
            for (i, banner) in rest.into_iter().enumerate() {
                let w = banner.win;
                // banner_geom reads stored heights of banners
                // before i — push first, then position.
                self.banners.push(banner);
                let (x, y, _, _) = self.banner_geom(i);
                let _ = self.conn.configure_window(w, &ConfigureWindowAux::new().x(x - mg).y(y - mg));
            }
            // Re-stack moved the windows: comp-off backdrops
            // must follow (scene repaints only that node;
            // comp-on this presents 0).
            let ids: Vec<u32> = self.banners.iter().map(|b| b.id).collect();
            for bid in ids {
                self.draw_banner(bid);
            }
            let _ = self.conn.flush();
        }
        emit_closed(id, reason);
    }

    fn toggle_center(&mut self) {
        if let Some(w) = self.center.take() {
            self.center_sb_drag = None;
            self.center_bg = None;
            if self.center_grabbed {
                self.center_grabbed = false;
                markhor_x11::ungrab_popup_pointer(&self.conn);
                let _ = self.conn.ungrab_keyboard(Time::CURRENT_TIME);
            }
            let _ = self.conn.destroy_window(w);
            let _ = self.conn.flush();
            return;
        }
        self.center_scroll = 0;
        self.center_exposes = 0;
        self.center_bg_gen = self.center_bg_gen.wrapping_add(1);
        // New window each open: re-present the retained
        // composite (rows repaint only if changed).
        self.center_scene.invalidate_present();
        // Frosted backdrop: snapshot before the panel window exists.
        self.center_bg = markhor_render::frosted_background(
            &self.conn,
            self.screen,
            self.root,
            &self.atoms,
            self.theme.metrics.blur_divisor,
        );
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let m = &self.theme.metrics;
        let w = 380;
        let x = sw as i32 - w;
        let y = m.panel_height;
        let h = sh as i32 - y;
        // v0.0.151: surface background pixel when comp-off
        // (the center is an opaque card there; comp-on keeps
        // transparent for the frosted entrance fade).
        let win = match markhor_x11::create_argb_window_bg(
            &self.conn,
            self.screen,
            self.root,
            x as i16,
            y as i16,
            w as u16,
            h as u16,
            self.visual,
            self.colormap,
            EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION | EventMask::EXPOSURE | EventMask::KEY_PRESS,
            true,
            if markhor_x11::comp_off(&self.conn, self.root) {
                0xff00_0000 | self.theme.theme.colors.surface_pixel()
            } else {
                0
            },
        ) {
            Ok(w) => w,
            Err(_) => return,
        };
        let _ = self.conn.map_window(win);
        self.center = Some(win);
        self.draw_center();
        // Item P8: opening closes other popups (epoch), and the
        // grabs make outside clicks + Esc dismiss us.
        self.center_epoch = markhor_x11::bump_popup_epoch(&self.conn, self.root, &self.atoms);
        self.center_grabbed = markhor_x11::grab_popup_pointer(&self.conn, win);
        if self.center_grabbed {
            let _ = self.conn.grab_keyboard(false, win, Time::CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC);
        }
        let _ = self.conn.flush();
    }

    /// v0.0.67 Center scrollbar press: a press on the thumb
    /// starts a drag (grab offset preserved, no jump); a
    /// press on the track pages/jumps per the scrollbar_click
    /// token. Returns true when the press landed on the
    /// scrollbar, checked before the Clear All / row zones so
    /// the gutter strip cannot be stolen. Only while the
    /// scrollbar is shown (scrollbar_visibility token): an
    /// invisible thumb is not a hidden grab target.
    fn center_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        let (_, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let m = self.theme.metrics.clone();
        let h = sh as i32 - m.panel_height;
        let total = self.history.len();
        let visible_rows = (((h as f64 - 74.0) / 84.0).floor() as usize).max(1);
        let shown = match m.scrollbar_visibility.as_str() {
            "when-scrolling" => self.center_last_scroll.elapsed().as_millis() < 1200,
            _ => true,
        };
        if !shown {
            return false;
        }
        let Some(sb) = center_scrollbar(h, total, visible_rows, self.center_scroll) else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs || x >= 380
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.center_last_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.center_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h));
            println!("NOTIFY_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.center_scroll, sb.max_off, y - sb.thumb_y);
        } else {
            let next = center_sb_click_offset(y, sb.track_y, sb.track_h,
                self.center_scroll, sb.max_off, visible_rows,
                m.scrollbar_click == "position");
            self.center_scroll = next;
            println!("NOTIFY_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw_center();
        true
    }

    /// Retained-mode Notice Center (v0.0.38): frosted
    /// background node + header node + one node per history
    /// row (id hashed from the notification id, so scrolling
    /// moves cached rasters without repainting, a new
    /// notification paints only its row, and Clear All
    /// damages only the vacated rows + empty state) +
    /// scrollbar node. Unchanged redraws present 0. Row text
    /// grayscale AA on the retained raster (named delta).
    fn draw_center(&mut self) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let Some(win) = self.center else { return };
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let w = 380;
        let h = sh as i32 - m.panel_height;
        let total = self.history.len();
        let visible_rows = (((h as f64 - 74.0) / 84.0).floor() as usize).max(1);
        let max_off = total.saturating_sub(visible_rows);
        if self.center_scroll > max_off {
            self.center_scroll = max_off;
        }
        let off = self.center_scroll;
        let dnd_on = dnd();
        // Rows actually on screen (same cut as the old draw).
        let rows: Vec<(usize, Notif)> = self
            .history
            .iter()
            .rev()
            .skip(off)
            .enumerate()
            .take_while(|(slot, _)| 74.0 + *slot as f64 * 84.0 <= h as f64 - 82.0)
            .map(|(slot, n)| (slot, n.clone()))
            .collect();
        let show_scrollbar = max_off > 0
            && match m.scrollbar_visibility.as_str() {
                "when-scrolling" => self.center_last_scroll.elapsed().as_millis() < 1200,
                _ => true,
            };

        let bg_version = {
            let mut v = VersionBuilder::new();
            v.u64(self.theme.generation)
                .u64(self.center_bg_gen)
                .bool(self.center_bg.is_some())
                .i32(w)
                .i32(h)
                .i32(m.panel_height);
            v.finish()
        };
        let header_version = {
            let mut v = VersionBuilder::new();
            v.u64(self.theme.generation).bool(dnd_on);
            v.finish()
        };
        let mut specs: Vec<NodeSpec> = vec![
            NodeSpec::new(1, Bounds::new(0, 0, w, h), bg_version),
            NodeSpec::new(2, Bounds::new(0, 0, w, 74), header_version),
        ];
        if total == 0 {
            let version = {
                let mut v = VersionBuilder::new();
                v.u64(self.theme.generation).str(&t.icon_theme).bool(m.mac_style_icons);
                v.finish()
            };
            specs.push(NodeSpec::new(3, Bounds::new(0, 74, w, (h - 74).max(0)), version));
        }
        for (slot, n) in &rows {
            let y = 74 + *slot as i32 * 84;
            let id = VersionBuilder::new().str("center-row").u64(n.id as u64).finish();
            let version = {
                let mut v = VersionBuilder::new();
                v.u64(self.theme.generation)
                    .str(&t.icon_theme)
                    .bool(m.mac_style_icons)
                    .str(&n.app)
                    .str(&n.summary)
                    .str(&n.body)
                    .str(&n.icon)
                    .str(&n.time);
                v.finish()
            };
            specs.push(NodeSpec::new(id, Bounds::new(0, y, w, 84), version));
        }
        // v0.0.67: one geometry helper for the painted thumb
        // and the press hit-test.
        let scrollbar = if show_scrollbar {
            center_scrollbar(h, total, visible_rows, off)
        } else {
            None
        };
        if let Some(sb) = &scrollbar {
            let version = {
                let mut v = VersionBuilder::new();
                v.u64(self.theme.generation)
                    .u64(off as u64)
                    .u64(total as u64)
                    .u64(visible_rows as u64);
                v.finish()
            };
            specs.push(NodeSpec::new(4, Bounds::new(sb.track_x, sb.track_y, 6, sb.track_h), version));
        }

        let icons = &mut self.icons;
        let bg = &self.center_bg;
        let conn = &self.conn;
        self.center_scene.frame(conn, win, w, h, &specs, &mut |id, ctx, _nw, _nh| {
            match id {
                1 => {
                    // Frosted glass (v0.0.7) + left border.
                    if let Some(bg) = bg {
                        let cx = sw as i32 - w;
                        let _ = ctx.set_source_surface(bg, -(cx as f64), -(m.panel_height as f64));
                        let _ = ctx.paint();
                        markhor_render::set(ctx, t.colors.c(&t.colors.menu_background).with_alpha(m.effective_translucency_alpha()));
                        ctx.rectangle(0.0, 0.0, w as f64, h as f64);
                        let _ = ctx.fill();
                    } else {
                        markhor_render::set(ctx, t.colors.c(&t.colors.menu_background).with_alpha(0.94));
                        ctx.rectangle(0.0, 0.0, w as f64, h as f64);
                        let _ = ctx.fill();
                    }
                    markhor_render::set(ctx, t.colors.c(&t.colors.border).with_alpha(0.6));
                    ctx.rectangle(0.0, 0.0, 1.0, h as f64);
                    let _ = ctx.fill();
                }
                2 => {
                    let mut fo = cairo::FontOptions::new().unwrap();
                    fo.set_antialias(cairo::Antialias::Gray);
                    ctx.set_font_options(&fo);
                    markhor_render::draw_text(ctx, 18.0, 14.0, &m.font_family, m.font_size + 2.0, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), "Notice Center");
                    // Clear All button (top right).
                    markhor_render::fill_rounded(ctx, (w - 96) as f64, 12.0, 80.0, (m.small_font_size.ceil() as i32 + 1 + 2 * m.spacing_sm) as f64, m.control_radius, t.colors.c(&t.colors.surface).with_alpha(0.8));
                    markhor_render::draw_text_box(ctx, (w - 96) as f64, (12 + m.spacing_sm) as f64, 80.0, &m.font_family, m.small_font_size + 1.0, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), "Clear All", true);
                    if dnd_on {
                        markhor_render::draw_text(ctx, 18.0, 44.0, &m.font_family, m.small_font_size + 1.0, markhor_render::Weight::Normal, t.colors.c(&t.colors.accent), "Do Not Disturb is on — banners are held");
                    }
                }
                3 => {
                    // Designed empty state, node-local (origin
                    // y=74): centred glyph + caption.
                    let ccy = (h as f64) / 2.0 - 60.0 - 74.0;
                    icons.draw_icon(ctx, "notification-empty", "", (w as f64 - 56.0) / 2.0, ccy, 56.0);
                    let mut fo = cairo::FontOptions::new().unwrap();
                    fo.set_antialias(cairo::Antialias::Gray);
                    ctx.set_font_options(&fo);
                    markhor_render::draw_text_box(ctx, 0.0, ccy + 68.0, w as f64, &m.font_family, m.font_size + 1.0, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), "No notifications", true);
                }
                4 => {
                    // Scrollbar thumb (v0.0.8 tokens; v0.0.67
                    // shared geometry), node-local origin
                    // (track_x, track_y).
                    if let Some(sb) = &scrollbar {
                        markhor_render::fill_rounded(ctx, 0.0, (sb.thumb_y - sb.track_y) as f64, 6.0, sb.thumb_h as f64, m.radius_xs, t.colors.c(&t.colors.text_secondary).with_alpha(0.7));
                    }
                }
                _ => {
                    let Some((slot, n)) = rows.iter().find(|(_, n)| {
                        VersionBuilder::new().str("center-row").u64(n.id as u64).finish() == id
                    }) else {
                        return;
                    };
                    let y = 74.0 + *slot as f64 * 84.0;
                    ctx.translate(0.0, -y);
                    let mut fo = cairo::FontOptions::new().unwrap();
                    fo.set_antialias(cairo::Antialias::Gray);
                    ctx.set_font_options(&fo);
                    markhor_render::fill_rounded(ctx, 12.0, y, (w - 24) as f64, (m.card_row_height + 12) as f64, m.radius_lg, t.colors.c(&t.colors.surface).with_alpha(0.75));
                    icons.draw_icon_app(ctx, &n.icon, &n.app, "", 22.0, y + 22.0, 32.0);
                    markhor_render::draw_text_box_vcenter(ctx, 64.0, y + 4.0, (w - 84) as f64, 20.0, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &n.summary, false);
                    markhor_render::draw_text_multiline(ctx, 64.0, y + 25.0, (w - 84) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &n.body, 2, false);
                    markhor_render::draw_text_vcenter(ctx, 64.0, y + 54.0, 18.0, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &format!("{} · {}", n.app, n.time));
                }
            }
        });
    }
}

// --- D-Bus service -----------------------------------------------------------

static SIGNAL_CONN: std::sync::OnceLock<zbus::blocking::Connection> = std::sync::OnceLock::new();

fn emit_closed(id: u32, reason: u32) {
    if let Some(conn) = SIGNAL_CONN.get() {
        let _ = conn.emit_signal(
            None::<&str>,
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications",
            "NotificationClosed",
            &(id, reason),
        );
    }
}

struct NotifyService {
    tx: Sender<Msg>,
    next_id: Arc<Mutex<u32>>,
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl NotifyService {
    fn notify(
        &self,
        app_name: &str,
        replaces_id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        _actions: Vec<String>,
        _hints: HashMap<String, zbus::zvariant::Value>,
        expire_timeout: i32,
    ) -> u32 {
        let id = if replaces_id != 0 {
            replaces_id
        } else {
            let mut n = self.next_id.lock().unwrap();
            *n += 1;
            *n
        };
        record_seen_app(app_name);
        let notif = Notif {
            id,
            app: if app_name.is_empty() { "App".into() } else { app_name.into() },
            summary: summary.into(),
            body: body.into(),
            icon: if app_icon.is_empty() { "dialog-information".into() } else { app_icon.into() },
            time: std::process::Command::new("date")
                .arg("+%H:%M")
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .unwrap_or_default(),
        };
        let _ = self.tx.send(Msg::New(notif, expire_timeout));
        id
    }

    fn close_notification(&self, id: u32) {
        let _ = self.tx.send(Msg::Close(id));
    }

    fn get_capabilities(&self) -> Vec<String> {
        vec!["body".into(), "body-markup".into(), "icon-static".into(), "persistence".into()]
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        (
            "Markhor Notification Daemon".into(),
            "Markhor".into(),
            markhor_core::version().into(),
            "1.2".into(),
        )
    }
}

fn main() {
    // v0.0.19 idle-PSS pass: return startup-transient heap pages
    // (icon/font decoding arenas) to the OS once settled, as
    // markhor-wm already does. One-shot; malloc_trim is thread-safe.
    markhor_render::spawn_heap_trim();
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(|s| s.as_str()) == Some("gui") {
        // Toggle the Notice Center of the running daemon.
        match markhor_ipc::call("notify", &serde_json::json!({"cmd": "toggle-center"})) {
            Ok(_) => std::process::exit(0),
            Err(e) => {
                eprintln!("[markhor-notify] daemon not reachable: {}", e);
                std::process::exit(1);
            }
        }
    }

    let (conn, screen) = match markhor_x11::connect() {
        Ok(v) => v,
        Err(e) => {
            markhor_core::log("markhor-notify", &format!("connect failed: {}", e));
            std::process::exit(1);
        }
    };
    let root = markhor_x11::root(&conn, screen);
    let atoms = markhor_x11::Atoms::load(&conn).expect("atoms");
    let (visual, colormap) = markhor_x11::argb_visual(&conn, screen).expect("ARGB visual");
    let theme = LiveTheme::new();

    let (tx, rx): (Sender<Msg>, Receiver<Msg>) = std::sync::mpsc::channel();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();

    // D-Bus thread.
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let service = NotifyService {
                tx,
                next_id: Arc::new(Mutex::new(0)),
            };
            let built: zbus::Result<zbus::blocking::Connection> = (|| {
                zbus::blocking::connection::Builder::session()?
                    .name("org.freedesktop.Notifications")?
                    .serve_at("/org/freedesktop/Notifications", service)?
                    .build()
            })();
            match built {
                Ok(conn) => {
                    let _ = SIGNAL_CONN.set(conn.clone());
                    let _ = ready_tx.send(Ok(()));
                    // Keep the thread (and connection) alive.
                    loop {
                        std::thread::sleep(std::time::Duration::from_secs(3600));
                    }
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e.to_string()));
                }
            }
        });
    }
    match ready_rx.recv_timeout(std::time::Duration::from_secs(5)) {
        Ok(Ok(())) => {
            println!("NOTIFY_READY dbus=org.freedesktop.Notifications");
            markhor_core::log("markhor-notify", "NOTIFY_READY");
        }
        Ok(Err(e)) => {
            markhor_core::log("markhor-notify", &format!("D-Bus unavailable: {} (banners/IPC still active)", e));
            println!("NOTIFY_READY dbus=unavailable");
        }
        Err(_) => {
            markhor_core::log("markhor-notify", "D-Bus setup timed out (no session bus?)");
            println!("NOTIFY_READY dbus=timeout");
        }
    }

    // IPC thread.
    {
        let tx = tx.clone();
        markhor_ipc::serve_background("notify", move |req| {
            match req.get("cmd").and_then(|c| c.as_str()) {
                Some("toggle-center") => {
                    let _ = tx.send(Msg::ToggleCenter);
                    serde_json::json!({"ok": true})
                }
                Some("clear-history") => {
                    let _ = tx.send(Msg::ClearHistory);
                    serde_json::json!({"ok": true})
                }
                _ => serde_json::json!({"ok": false, "error": "unknown cmd"}),
            }
        });
    }

    let epoch_atom = markhor_x11::popup_epoch_atom(&conn);
    let mut daemon = Daemon {
        conn,
        screen,
        root,
        atoms,
        visual,
        colormap,
        icons: markhor_render::IconCache::new(&theme.theme.icon_theme.clone()),
        theme,
        history: load_history(),
        banners: Vec::new(),
        center: None,
        center_scroll: 0,
        center_last_scroll: std::time::Instant::now(),
        center_sb_drag: None,
        center_bg: None,
        center_scene: markhor_render::scene::Scene::new(),
        center_bg_gen: 0,
        center_exposes: 0,
        center_epoch: 0,
        center_grabbed: false,
        epoch_atom,
        tx,
    };
    let _ = daemon.conn.change_window_attributes(daemon.root, &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE));

    loop {
        // Drain messages.
        while let Ok(msg) = rx.try_recv() {
            match msg {
                Msg::New(n, expire) => {
                    if app_disabled(&n.app) {
                        markhor_core::log("markhor-notify", &format!("NOTIF_DROPPED app={} (disabled in Settings)", n.app));
                        continue;
                    }
                    daemon.history.retain(|h| h.id != n.id);
                    daemon.history.push(n.clone());
                    if daemon.history.len() > 50 {
                        daemon.history.remove(0);
                    }
                    save_history(&daemon.history);
                    daemon.show_banner(&n, expire);
                    if daemon.center.is_some() {
                        daemon.draw_center();
                    }
                }
                Msg::Close(id) => daemon.dismiss(id, 3),
                Msg::ToggleCenter => daemon.toggle_center(),
                Msg::ClearHistory => {
                    daemon.history.clear();
                    save_history(&daemon.history);
                    if daemon.center.is_some() {
                        daemon.draw_center();
                    }
                }
            }
        }
        // Expire banners.
        let now = std::time::Instant::now();
        let expired: Vec<u32> = daemon
            .banners
            .iter()
            .filter(|b| now.duration_since(b.shown).as_millis() as i32 >= b.expire_ms)
            .map(|b| b.id)
            .collect();
        for id in expired {
            daemon.dismiss(id, 1);
        }
        if daemon.theme.poll() {
            daemon.icons.set_theme(&daemon.theme.theme.icon_theme.clone());
            let ids: Vec<u32> = daemon.banners.iter().map(|b| b.id).collect();
            for id in ids {
                daemon.draw_banner(id);
            }
            if daemon.center.is_some() {
                daemon.draw_center();
            }
        }
        // v0.0.19 banner entrance tick: redraw unsettled banners
        // each loop pass.
        let animating: Vec<u32> = daemon
            .banners
            .iter()
            .filter(|b| entrance_active(Some(&b.entrance), &daemon.theme.metrics))
            .map(|b| b.id)
            .collect();
        for id in &animating {
            daemon.draw_banner(*id);
        }
        let event = match daemon.conn.poll_for_event() {
            Ok(Some(e)) => e,
            Ok(None) => {
                std::thread::sleep(std::time::Duration::from_millis(if animating.is_empty() { 40 } else { daemon.theme.metrics.frame_interval_ms(daemon.theme.metrics.reduced_performance(markhor_x11::comp_off(&daemon.conn, daemon.root))) }));
                continue;
            }
            Err(_) => break,
        };
        match event {
            Event::PropertyNotify(e) => {
                // Item P8: another shell popup opened — close.
                if e.atom == daemon.epoch_atom
                    && daemon.center.is_some()
                    && markhor_x11::popup_epoch(&daemon.conn, daemon.root) != daemon.center_epoch
                {
                    daemon.toggle_center();
                    println!("NOTIFY_CENTER_EPOCH_CLOSE");
                }
            }
            Event::KeyPress(e) => {
                if e.detail == 9 && daemon.center.is_some() {
                    daemon.toggle_center();
                }
            }
            Event::Expose(e) => {
                if e.count > 0 { continue; } // coalesce shape-expose burst (v0.0.53)
                if let Some(b) = daemon.banners.iter_mut().find(|b| b.win == e.window) {
                    // First expose is the map expose (already
                    // presented; scene sends 0). Later exposes
                    // mean uncover: re-present the composite.
                    if b.exposes > 0 {
                        b.scene.invalidate_present();
                    }
                    b.exposes += 1;
                    let id = b.id;
                    daemon.draw_banner(id);
                } else if Some(e.window) == daemon.center {
                    if daemon.center_exposes > 0 {
                        daemon.center_scene.invalidate_present();
                    }
                    daemon.center_exposes += 1;
                    daemon.draw_center();
                }
            }
            Event::MotionNotify(e) => {
                // v0.0.67: Center scrollbar thumb drag scrolls
                // live 1:1 (row units).
                if Some(e.event) == daemon.center {
                    if let Some((grab, track_y, track_h, thumb_h)) = daemon.center_sb_drag {
                        let (_, sh) = markhor_x11::screen_size(&daemon.conn, daemon.screen);
                        let h = sh as i32 - daemon.theme.metrics.panel_height;
                        let visible_rows = (((h as f64 - 74.0) / 84.0).floor() as usize).max(1);
                        let max_off = daemon.history.len().saturating_sub(visible_rows);
                        let next = center_sb_drag_offset(e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                        daemon.center_last_scroll = std::time::Instant::now();
                        if next != daemon.center_scroll {
                            daemon.center_scroll = next;
                            println!("NOTIFY_SB_DRAG offset={} max={}", next, max_off);
                            daemon.draw_center();
                        }
                    }
                }
            }
            Event::ButtonRelease(e) => {
                // v0.0.67: release ends a Center scrollbar drag,
                // wherever the pointer is (popup grab delivers
                // it here even outside the panel).
                if e.detail == 1 && daemon.center_sb_drag.take().is_some() {
                    let (_, sh) = markhor_x11::screen_size(&daemon.conn, daemon.screen);
                    let h = sh as i32 - daemon.theme.metrics.panel_height;
                    let visible_rows = (((h as f64 - 74.0) / 84.0).floor() as usize).max(1);
                    let max_off = daemon.history.len().saturating_sub(visible_rows);
                    println!("NOTIFY_SB_DRAG_END offset={} max={}", daemon.center_scroll, max_off);
                    daemon.draw_center();
                }
            }
            Event::ButtonPress(e) => {
                if let Some((id, bh, truncated)) = daemon.banners.iter().find(|b| b.win == e.event).map(|b| (b.id, b.height, b.truncated)) {
                    // Item K1: a click in the shadow margin is
                    // OUTSIDE the card — it must not dismiss.
                    let mg = daemon.mg();
                    let (_, _, bw, _) = daemon.banner_geom(0);
                    let (cx, cy) = (e.event_x as i32 - mg, e.event_y as i32 - mg);
                    if cx >= 4 && cx < bw - 4 && cy >= 2 && cy < bh - 2 {
                        daemon.dismiss(id, 2);
                        // v0.0.16: a body too long for the banner
                        // cap stays reachable — the click opens
                        // the Center, where it wraps in full.
                        if truncated && daemon.center.is_none() {
                            daemon.toggle_center();
                            println!("BANNER_CLICK_CENTER id={}", id);
                        }
                    }
                } else if Some(e.event) == daemon.center {
                    // Item P8: while grabbed, an outside press is
                    // delivered here with root coords outside the
                    // Center's rect — dismiss, consumed.
                    if daemon.center_grabbed && e.detail != 4 && e.detail != 5 {
                        let (sw2, _) = markhor_x11::screen_size(&daemon.conn, daemon.screen);
                        let (rx, ry) = (e.root_x as i32, e.root_y as i32);
                        if rx < sw2 as i32 - 380 || ry < daemon.theme.metrics.panel_height {
                            daemon.toggle_center();
                            let _ = daemon.conn.flush();
                            continue;
                        }
                    }
                    if e.detail == 4 || e.detail == 5 {
                        // Wheel (v0.0.8 scroll tokens): 3 items per
                        // notch, scaled/signed by the shared tokens.
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * daemon.theme.metrics.scroll_factor()).round() as i32;
                        let next = (daemon.center_scroll as i32 + delta).max(0) as usize;
                        daemon.center_scroll = next.min(daemon.history.len());
                        daemon.center_last_scroll = std::time::Instant::now();
                        daemon.draw_center();
                    } else if e.detail == 1
                        && daemon.center_scrollbar_press(e.event_x as i32, e.event_y as i32) {
                        // v0.0.67 thumb drag / track click handled.
                    } else if e.event_x >= 380 - 96 && e.event_x < 380 - 16 && e.event_y >= 12 && e.event_y < 36 {
                        // Clear All button zone.
                        daemon.history.clear();
                        save_history(&daemon.history);
                        daemon.center_scroll = 0;
                        daemon.draw_center();
                    }
                }
            }
            _ => {}
        }
        let _ = daemon.conn.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seen_apps_retained_past_fifty_sorted_deduped() {
        // 60 fillers already seen; the 61st app sorts last
        // alphabetically, exactly the one the old
        // sort-then-truncate(50) dropped on every write.
        let mut list: Vec<String> =
            (1..=60).map(|i| format!("NotifyApp{:02}", i)).collect();
        list = seen_apps_with(list, "Zqxwtarget Notify").unwrap();
        assert_eq!(list.len(), 61);
        assert_eq!(list.last().map(|s| s.as_str()), Some("Zqxwtarget Notify"));
        let mut sorted = list.clone();
        sorted.sort();
        assert_eq!(list, sorted);
        // Dedupe and empty names write nothing.
        assert!(seen_apps_with(list.clone(), "Zqxwtarget Notify").is_none());
        assert!(seen_apps_with(list, "").is_none());
    }

    #[test]
    fn center_scrollbar_drag_and_click_offsets() {
        // 1280x800 panel: Center h=772, track y=74 h=682,
        // 30 notifications, 8 visible rows, max offset 22,
        // thumb h=181, travel 501.
        let sb = center_scrollbar(772, 30, 8, 0).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (370, 74, 682));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off), (74, 181, 22));
        // No overflow, no scrollbar.
        assert!(center_scrollbar(772, 8, 8, 0).is_none());
        assert!(center_scrollbar(772, 3, 8, 0).is_none());
        // Bottom offset puts the thumb flush with the track end.
        let end = center_scrollbar(772, 30, 8, 22).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 74 + 682);
        // Grabbed 90 px into the thumb at offset 0: no jump,
        // half travel (+250) is half the offset range, ends
        // clamp, no overflow stays 0.
        assert_eq!(center_sb_drag_offset(164, 90, 74, 682, 181, 22), 0);
        assert_eq!(center_sb_drag_offset(414, 90, 74, 682, 181, 22), 11);
        assert_eq!(center_sb_drag_offset(665, 90, 74, 682, 181, 22), 22);
        assert_eq!(center_sb_drag_offset(9999, 90, 74, 682, 181, 22), 22);
        assert_eq!(center_sb_drag_offset(-9999, 90, 74, 682, 181, 22), 0);
        assert_eq!(center_sb_drag_offset(400, 90, 74, 682, 181, 0), 0);
        // Round-trip: dragging to the painted thumb position
        // returns (within a row) the offset it was painted at.
        let mid = center_scrollbar(772, 30, 8, 11).unwrap();
        assert!((center_sb_drag_offset(mid.thumb_y + 90, 90, 74, 682, mid.thumb_h, 22) as i32 - 11).abs() <= 1);
        // Track click: page = one visible screen (8 rows),
        // position jumps proportionally.
        assert_eq!(center_sb_click_offset(700, 74, 682, 11, 22, 8, false), 19);
        assert_eq!(center_sb_click_offset(100, 74, 682, 11, 22, 8, false), 3);
        assert_eq!(center_sb_click_offset(415, 74, 682, 0, 22, 8, true), 11);
        assert_eq!(center_sb_click_offset(400, 74, 682, 0, 0, 8, false), 0);
    }
}
