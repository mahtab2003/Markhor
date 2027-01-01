// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-screenshot — Screenshot for Markhor (v0.0.8 ecosystem).
//!
//! Full-screen / region / window capture through the compositor's
//! overlay GetImage path (the same read the proof scripts use), a
//! region selector drawn over the frozen snapshot, a floating
//! thumbnail after each save, and an annotator (pen / highlight /
//! rectangle / arrow / text, colour swatches, undo/redo,
//! fit-to-window scaling for large images). The save folder is a token in
//! ~/.config/markhor/screenshot.toml (default
//! ~/Pictures/Screenshots). Modes: (none) chooser window,
//! --full, --region, --window, --annotate <png>.

use std::path::PathBuf;
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;

use markhor_appkit::{decode_key, edit_line, heading, text_field, Hits, Key};
use markhor_theme::LiveTheme;

/// v0.0.48: retained-scene frame for Screenshot's four
/// surfaces (chooser, annotator, region overlay, floating
/// thumbnail). Each surface describes backdrop/content
/// nodes with versions hashed from the state their pixels
/// depend on; only changed nodes repaint and only damaged
/// blocks present. The first node painted in a frame
/// captures the hit list the body rebuilds; later nodes
/// discard theirs; an unchanged frame paints/presents 0
/// and keeps the previous hits. `bg` fills node 1 (the
/// backdrop) when given; overlay/thumbnail paint their own
/// backdrop in the body. Screenshot has no HoverTracker:
/// plain appkit button/field, no hover/pressed/focus-ring
/// rendering to hash (the folder field's focus + caret and
/// the ink selection ring are hashed as state). Named
/// delta, as prior tranches: text grayscale AA on
/// transparent retained rasters.
#[allow(clippy::too_many_arguments)]
fn scene_frame(
    scene: &mut markhor_render::scene::Scene,
    conn: &markhor_x11::Conn,
    win: Window,
    w: i32,
    h: i32,
    specs: &[markhor_render::scene::NodeSpec],
    m: &markhor_theme::Metrics,
    bg: Option<markhor_theme::Rgba>,
    hits: &mut Hits,
    hits_painted: &mut bool,
    body: &mut dyn FnMut(u64, &cairo::Context, &mut Hits),
) {
    *hits_painted = false;
    let bounds: std::collections::HashMap<u64, markhor_render::scene::Bounds> =
        specs.iter().map(|s| (s.id, s.bounds)).collect();
    let mut sc = std::mem::take(scene);
    sc.frame_present_changed_begin();
    let mut stats = sc.frame_to_surface(w, h, specs, &mut |id, ctx, _nw, _nh| {
        let b = bounds[&id];
        if id == 1 {
            if let Some(bg) = bg {
                markhor_render::set(ctx, bg);
                ctx.rectangle(0.0, 0.0, b.w as f64, b.h as f64);
                let _ = ctx.fill();
                return;
            }
        }
        let mut fo = cairo::FontOptions::new().unwrap();
        fo.set_antialias(cairo::Antialias::Gray);
        ctx.set_font_options(&fo);
        ctx.save().unwrap();
        ctx.rectangle(0.0, 0.0, b.w as f64, b.h as f64);
        ctx.clip();
        ctx.translate(-b.x as f64, -b.y as f64);
        let saved = std::mem::take(hits);
        body(id, ctx, hits);
        if *hits_painted {
            *hits = saved;
        } else {
            *hits_painted = true;
        }
        ctx.restore().unwrap();
    });
    sc.frame_present_changed_finish(conn, win, w, h, m.repaint_block_px, &mut stats);
    *scene = sc;
}

/// Version builder seeded with theme generation/mode + node
/// id, as in the v0.0.43-47 tranches.
fn node_spec(
    gen: u64,
    mode: &str,
    id: u64,
    b: markhor_render::scene::Bounds,
    extra: &dyn Fn(&mut markhor_render::scene::VersionBuilder),
) -> markhor_render::scene::NodeSpec {
    use markhor_render::scene::{NodeSpec, VersionBuilder};
    let mut v = VersionBuilder::new();
    v.u64(gen).str(mode).u64(id);
    extra(&mut v);
    NodeSpec::new(id, b, v.finish())
}

#[derive(serde::Deserialize, serde::Serialize, Clone)]
struct ShotCfg {
    save_folder: String,
    #[serde(default)]
    delay_secs: u32,
    #[serde(default)]
    copy_to_clipboard: bool,
    #[serde(default = "default_true")]
    show_thumbnail: bool,
    /// Phase 4 (§6.2 options): draw the pointer into
    /// captures / recordings.
    #[serde(default)]
    show_pointer: bool,
}

fn default_true() -> bool {
    true
}

impl Default for ShotCfg {
    fn default() -> Self {
        Self { save_folder: "~/Pictures/Screenshots".into(), delay_secs: 0, copy_to_clipboard: false, show_thumbnail: true, show_pointer: false }
    }
}

/// Copy a PNG file to the X clipboard (xclip image/png target).
fn copy_png_to_clipboard(path: &PathBuf) -> bool {
    let ok = std::process::Command::new("xclip")
        .args(["-selection", "clipboard", "-t", "image/png", "-i"])
        .arg(path)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if ok {
        println!("SCREENSHOT_COPIED path={}", path.to_string_lossy());
    }
    ok
}

fn after_capture(cfg: &ShotCfg, path: &PathBuf) {
    if cfg.copy_to_clipboard {
        copy_png_to_clipboard(path);
    }
}

fn cfg_path() -> PathBuf {
    markhor_core::config_dir().join("screenshot.toml")
}

fn load_cfg() -> ShotCfg {
    // Per-field (round-6): one bad field (delay_secs =
    // "soon", a huge delay that slept for years and
    // looked like a hang) must not reset the whole
    // config — the next save then wiped the user's
    // save folder. Corrupt files are preserved by
    // read_toml_json.
    let v = markhor_core::read_toml_json(&cfg_path());
    let d = ShotCfg::default();
    ShotCfg {
        save_folder: v.get("save_folder").and_then(|x| x.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.to_string()).unwrap_or(d.save_folder),
        delay_secs: v.get("delay_secs").and_then(|x| x.as_i64())
            .map(|n| n.clamp(0, 60) as u32).unwrap_or(0),
        copy_to_clipboard: v.get("copy_to_clipboard")
            .and_then(|x| x.as_bool()).unwrap_or(false),
        show_thumbnail: v.get("show_thumbnail")
            .and_then(|x| x.as_bool()).unwrap_or(true),
        show_pointer: v.get("show_pointer")
            .and_then(|x| x.as_bool()).unwrap_or(false),
    }
}

fn save_cfg(c: &ShotCfg) {
    // Atomic + unknown keys preserved (write_toml_json
    // merges), parent recreated if deleted mid-session.
    let mut v = markhor_core::read_toml_json(&cfg_path());
    if let Some(o) = v.as_object_mut() {
        o.insert("save_folder".into(), c.save_folder.clone().into());
        o.insert("delay_secs".into(), (c.delay_secs.min(60) as i64).into());
        o.insert("copy_to_clipboard".into(), c.copy_to_clipboard.into());
        o.insert("show_thumbnail".into(), c.show_thumbnail.into());
        o.insert("show_pointer".into(), c.show_pointer.into());
    }
    match markhor_core::write_toml_json(&cfg_path(), &v) {
        Ok(()) => println!("SCREENSHOT_OPTIONS delay={} copy={} thumbnail={} pointer={} folder={}", c.delay_secs, c.copy_to_clipboard, c.show_thumbnail, c.show_pointer, c.save_folder),
        Err(e) => println!("SCREENSHOT_OPTIONS_SAVE_FAILED {e}"),
    }
}

fn expand_home(p: &str) -> PathBuf {
    if p == "~" {
        markhor_core::home_dir()
    } else if let Some(rest) = p.strip_prefix("~/") {
        markhor_core::home_dir().join(rest)
    } else {
        PathBuf::from(p)
    }
}

fn timestamp_name() -> String {
    let out = std::process::Command::new("date").arg("+%Y-%m-%d at %H.%M.%S").output();
    let stamp = out
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|_| "shot".into());
    format!("Screenshot {}.png", stamp)
}

/// Snapshot the whole screen: compositor overlay when present
/// (the composited desktop), else the root window.
fn snapshot_screen(conn: &markhor_x11::Conn, screen: usize) -> Option<cairo::ImageSurface> {
    let root = markhor_x11::root(conn, screen);
    let atoms = markhor_x11::Atoms::load(conn).ok()?;
    let overlay = markhor_render::overlay_window(conn, root, &atoms);
    if overlay != 0 {
        if let Some(s) = markhor_render::snapshot_overlay(conn, screen, overlay) {
            return Some(s);
        }
    }
    let (sw, sh) = markhor_x11::screen_size(conn, screen);
    let img = conn
        .get_image(ImageFormat::Z_PIXMAP, root, 0, 0, sw, sh, u32::MAX)
        .ok()?
        .reply()
        .ok()?;
    if img.data.len() < (sw as usize) * (sh as usize) * 4 {
        return None;
    }
    let mut surf = cairo::ImageSurface::create(cairo::Format::ARgb32, sw as i32, sh as i32).ok()?;
    {
        let mut data = surf.data().ok()?;
        for (i, px) in img.data.chunks_exact(4).enumerate() {
            let o = i * 4;
            data[o] = px[0];
            data[o + 1] = px[1];
            data[o + 2] = px[2];
            data[o + 3] = 0xff;
        }
    }
    surf.mark_dirty();
    Some(surf)
}

fn crop(src: &cairo::ImageSurface, x: i32, y: i32, w: i32, h: i32) -> Option<cairo::ImageSurface> {
    if w <= 0 || h <= 0 {
        return None;
    }
    let out = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).ok()?;
    let ctx = cairo::Context::new(&out).ok()?;
    ctx.set_source_surface(src, -(x as f64), -(y as f64)).ok()?;
    ctx.paint().ok()?;
    drop(ctx);
    Some(out)
}

/// S11-014: same-second captures used to OVERWRITE each
/// other (a 400x250 region replaced by a 4x3). Atomic
/// create_new with a macOS-style " 2", " 3" uniquifier.
fn unique_shot_path(dir: &std::path::Path, name: &str)
    -> Option<(PathBuf, std::fs::File)>
{
    let stem = name.strip_suffix(".png").unwrap_or(name);
    for n in 1..1000 {
        let cand = if n == 1 {
            dir.join(name)
        } else {
            dir.join(format!("{} {}.png", stem, n))
        };
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&cand) {
            Ok(f) => return Some((cand, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return None,
        }
    }
    None
}

fn save_surface(surf: &cairo::ImageSurface, cfg: &ShotCfg) -> Option<PathBuf> {
    let dir = expand_home(&cfg.save_folder);
    std::fs::create_dir_all(&dir).ok()?;
    let (path, mut f) = unique_shot_path(&dir, &timestamp_name())?;
    if surf.write_to_png(&mut f).is_err() {
        drop(f);
        let _ = std::fs::remove_file(&path);
        return None;
    }
    Some(path)
}

/// Phase 4 show-pointer: the compositor snapshot has no
/// cursor in it, so draw the standard arrow at the live
/// pointer position (offset by the crop origin).
fn draw_pointer(surf: &cairo::ImageSurface, x: f64, y: f64) {
    if let Ok(ctx) = cairo::Context::new(surf) {
        let pts = [
            (0.0, 0.0), (0.0, 17.0), (4.5, 13.0), (7.0, 19.0),
            (9.5, 17.5), (7.0, 11.5), (12.0, 11.5),
        ];
        ctx.new_path();
        for (i, (px, py)) in pts.iter().enumerate() {
            if i == 0 {
                ctx.move_to(x + px, y + py);
            } else {
                ctx.line_to(x + px, y + py);
            }
        }
        ctx.close_path();
        ctx.set_source_rgba(1.0, 1.0, 1.0, 1.0);
        let _ = ctx.fill_preserve();
        ctx.set_source_rgba(0.0, 0.0, 0.0, 1.0);
        ctx.set_line_width(1.2);
        let _ = ctx.stroke();
    }
    surf.mark_dirty();
}

fn maybe_draw_pointer(
    conn: &markhor_x11::Conn,
    screen: usize,
    cfg: &ShotCfg,
    surf: &cairo::ImageSurface,
    ox: i32,
    oy: i32,
) {
    if !cfg.show_pointer {
        return;
    }
    let root = markhor_x11::root(conn, screen);
    if let Ok(cookie) = conn.query_pointer(root) {
        if let Ok(r) = cookie.reply() {
            draw_pointer(surf, (r.root_x as i32 - ox) as f64, (r.root_y as i32 - oy) as f64);
        }
    }
}

/// Phase 4 record mode (§6.2): ffmpeg x11grab to MP4 in
/// the save folder. Absent ffmpeg = no Record menu item
/// (wired-or-absent), never a dead control.
fn ffmpeg_available() -> bool {
    markhor_core::which("ffmpeg")
}

fn record_args(
    display: &str,
    w: u16,
    h: u16,
    secs: Option<u32>,
    show_pointer: bool,
    path: &std::path::Path,
) -> Vec<String> {
    let mut a: Vec<String> = vec![
        "-y".into(),
        "-f".into(), "x11grab".into(),
        "-framerate".into(), "30".into(),
        "-video_size".into(), format!("{}x{}", w, h),
        "-draw_mouse".into(), if show_pointer { "1".into() } else { "0".into() },
        "-i".into(), display.into(),
    ];
    if let Some(secs) = secs {
        a.push("-t".into());
        a.push(secs.to_string());
    }
    a.extend([
        // Owner cap: never render video above 720p; also
        // force even dimensions (libx264/yuv420p rejects an
        // odd-sized screen like 1366x769 outright).
        "-vf".into(),
        "scale='min(1280,iw)':'min(720,ih)':force_original_aspect_ratio=decrease,scale=trunc(iw/2)*2:trunc(ih/2)*2".into(),
        "-c:v".into(), "libx264".into(),
        "-pix_fmt".into(), "yuv420p".into(),
        "-preset".into(), "veryfast".into(),
        path.to_string_lossy().to_string(),
    ]);
    a
}

fn start_recording(
    conn: &markhor_x11::Conn,
    screen: usize,
    cfg: &ShotCfg,
    secs: Option<u32>,
) -> Result<(std::process::Child, PathBuf), String> {
    if !ffmpeg_available() {
        return Err("ffmpeg is not installed; recording unavailable".into());
    }
    let dir = expand_home(&cfg.save_folder);
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {}", dir.display(), e))?;
    let name = timestamp_name()
        .replace("Screenshot", "Screen Recording")
        .replace(".png", ".mp4");
    let mut path = dir.join(&name);
    let mut n = 2;
    while std::fs::symlink_metadata(&path).is_ok() {
        path = dir.join(name.replace(".mp4", &format!(" {}.mp4", n)));
        n += 1;
    }
    let (w, h) = markhor_x11::screen_size(conn, screen);
    let display = std::env::var("DISPLAY").unwrap_or_else(|_| ":0".into());
    let child = std::process::Command::new("ffmpeg")
        .args(record_args(&display, w, h, secs, cfg.show_pointer, &path))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot start ffmpeg: {}", e))?;
    println!("SCREENSHOT_RECORD_START path={}", path.display());
    Ok((child, path))
}

/// Stop ffmpeg cleanly (SIGINT finalises the MP4 moov atom;
/// SIGKILL would corrupt it).
fn stop_recording(mut child: std::process::Child, path: &PathBuf) -> bool {
    let _ = std::process::Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
    }
    let ok = path.metadata().map(|m| m.len() > 0).unwrap_or(false);
    println!("SCREENSHOT_RECORD_STOP path={} ok={}", path.display(), ok);
    ok
}

/// Floating thumbnail (override-redirect, bottom-right) shown after
/// a save; click opens the annotator, auto-dismisses after ~6 s.
fn show_thumbnail(conn: &markhor_x11::Conn, screen: usize, theme: &LiveTheme, img: cairo::ImageSurface, path: &PathBuf) {
    let (sw, sh) = markhor_x11::screen_size(conn, screen);
    let tw = 220;
    // 2026-12-17 (Weather spacing sweep, same defect):
    // the two caption lines were sized points-as-pixels
    // (10+10, 14 px advance, ~5 px under the last ink).
    // Real pixel lines under the 8+96 image, spacing_sm
    // above and below: 152 -> 160 at default.
    let cap_line = markhor_appkit::text_line_px(theme.metrics.small_font_size, theme.metrics.line_height_factor);
    let cap_h = theme.metrics.spacing_sm + cap_line + theme.metrics.spacing_xs + cap_line + theme.metrics.spacing_sm;
    let th = 104 + cap_h;
    let x = sw as i32 - tw - 18;
    let y = sh as i32 - th - 60;
    let root = markhor_x11::root(conn, screen);
    let Some((visual, colormap)) = markhor_x11::argb_visual(conn, screen) else { return };
    let win = match markhor_x11::create_argb_window(conn, screen, root, x as i16, y as i16, tw as u16, th as u16, visual, colormap, EventMask::BUTTON_PRESS | EventMask::EXPOSURE, true) {
        Ok(w) => w,
        Err(_) => return,
    };
    let _ = conn.map_window(win);
    let _ = conn.flush();
    // v0.0.48 scene: card / image / caption nodes.
    let mut scene = markhor_render::scene::Scene::new();
    let mut hits_painted = false;
    let render = |scene: &mut markhor_render::scene::Scene, hits_painted: &mut bool| {
        let m = theme.metrics.clone();
        let t = theme.theme.clone();
        use markhor_render::scene::Bounds;
        let path_s = path.to_string_lossy().to_string();
        let specs = vec![
            node_spec(theme.generation, &t.mode, 1, Bounds::new(0, 0, tw, th), &|v| { v.str(&path_s); }),
            node_spec(theme.generation, &t.mode, 2, Bounds::new(8, 8, tw - 16, 104), &|v| { v.str(&path_s); }),
            node_spec(theme.generation, &t.mode, 3, Bounds::new(0, th - cap_h, tw, cap_h), &|v| { v.str(&path_s); }),
        ];
        scene_frame(scene, conn, win, tw, th, &specs, &m, None,
            &mut Hits::default(), hits_painted, &mut |id, ctx, _hits| {
        if id == 1 {
        // v0.0.53: shaped opaque card comp-off, no backdrop.
        let comp_off = markhor_x11::comp_off(conn, root);
        if comp_off {
            markhor_render::shape_window_rounded(conn, win, 0, 0, tw, th, m.card_radius);
        }
        markhor_render::fill_rounded(ctx, 0.0, 0.0, tw as f64, th as f64, m.card_radius, t.colors.c(&t.colors.surface).with_alpha(if comp_off { 1.0 } else { 0.97 }));
        }
        let iw = img.width() as f64;
        let ih = img.height() as f64;
        let scale = ((tw - 16) as f64 / iw).min(96.0 / ih);
        ctx.save().unwrap();
        ctx.translate(8.0, 8.0);
        ctx.scale(scale, scale);
        let _ = ctx.set_source_surface(&img, 0.0, 0.0);
        let _ = ctx.paint();
        ctx.restore().unwrap();
        markhor_render::draw_text(ctx, 10.0, (th - m.spacing_sm - 2 * cap_line - m.spacing_xs) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "Screenshot saved");
        markhor_render::draw_text(ctx, 10.0, (th - m.spacing_sm - cap_line) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "Click to annotate");
        });
    };
    render(&mut scene, &mut hits_painted);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
    let started = std::time::Instant::now();
    while std::time::Instant::now() < deadline {
        let Some(ev) = markhor_appkit::poll_event(conn) else { continue };
        if let Event::Expose(e) = &ev {
            if e.window == win && e.count == 0 {
                scene.invalidate_present();
                render(&mut scene, &mut hits_painted);
            }
        }
        if let Event::ButtonPress(_) = ev {
            let _ = conn.destroy_window(win);
            let _ = conn.flush();
            annotate(conn, screen, theme, path.clone());
            return;
        }
        if started.elapsed() > std::time::Duration::from_secs(6) {
            break;
        }
    }
    let _ = conn.destroy_window(win);
    let _ = conn.flush();
}

// --- Annotator ---------------------------------------------------------------
//
// v0.0.26 completion: Highlight tool, colour swatches, undo/redo
// (toolbar buttons + menus + Cmd+Z / Cmd+Shift+Z), a status line
// (tool / colour / mark count / saved state / zoom), keyboard tool
// shortcuts (P/H/R/A/T when not typing), and fit-to-window scaling
// for large images (pointer coords map back to image coords; the
// saved PNG is always full resolution). Done saves first when
// there are unsaved marks (macOS Markup behaviour); if that save
// fails the window stays open with the status still "Unsaved".
//
// Geometry/colour are token-driven from markhor-theme Metrics/Colors
// (spacing_*, button_height, font sizes, traffic_*/accent/text
// colours). The only literals left are the ones with no token:
// the window size cap and the highlight alpha below, plus the
// stroke-width ratio derived from font_size in `annot_style`.

/// Window cap for the annotator (no Metrics token exists).
const ANNOT_MAX_W: i32 = 1200;
const ANNOT_MAX_H: i32 = 860;
/// Highlight translucency (no Metrics token exists): wide stroke
/// at this alpha so the underlying pixels/text stay readable.
const HIGHLIGHT_ALPHA: f64 = 0.45;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tool {
    Pen,
    Highlight,
    Rect,
    Arrow,
    Text,
}

impl Tool {
    fn name(self) -> &'static str {
        match self {
            Tool::Pen => "pen",
            Tool::Highlight => "highlight",
            Tool::Rect => "rectangle",
            Tool::Arrow => "arrow",
            Tool::Text => "text",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Tool::Pen => "Pen",
            Tool::Highlight => "Highlight",
            Tool::Rect => "Rectangle",
            Tool::Arrow => "Arrow",
            Tool::Text => "Text",
        }
    }
    fn action(self) -> &'static str {
        match self {
            Tool::Pen => "tool:pen",
            Tool::Highlight => "tool:highlight",
            Tool::Rect => "tool:rect",
            Tool::Arrow => "tool:arrow",
            Tool::Text => "tool:text",
        }
    }
    fn from_action(act: &str) -> Option<Tool> {
        [Tool::Pen, Tool::Highlight, Tool::Rect, Tool::Arrow, Tool::Text]
            .into_iter()
            .find(|t| t.action() == act)
    }
    fn from_shortcut(c: char) -> Option<Tool> {
        match c.to_ascii_lowercase() {
            'p' => Some(Tool::Pen),
            'h' => Some(Tool::Highlight),
            'r' => Some(Tool::Rect),
            'a' => Some(Tool::Arrow),
            't' => Some(Tool::Text),
            _ => None,
        }
    }
    const ALL: [Tool; 5] = [Tool::Pen, Tool::Highlight, Tool::Rect, Tool::Arrow, Tool::Text];
}

/// Ink swatches, resolved against theme colour tokens at use time
/// (red = traffic_close, blue = accent, green = traffic_max,
/// black = text). Highlight ignores the ink: it is always the
/// traffic_min yellow at HIGHLIGHT_ALPHA, so it reads as a
/// highlighter whatever swatch is selected.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Ink {
    Red,
    Blue,
    Green,
    Black,
}

impl Ink {
    fn name(self) -> &'static str {
        match self {
            Ink::Red => "red",
            Ink::Blue => "blue",
            Ink::Green => "green",
            Ink::Black => "black",
        }
    }
    fn action(self) -> &'static str {
        match self {
            Ink::Red => "color:red",
            Ink::Blue => "color:blue",
            Ink::Green => "color:green",
            Ink::Black => "color:black",
        }
    }
    fn from_action(act: &str) -> Option<Ink> {
        Ink::ALL.into_iter().find(|i| i.action() == act)
    }
    fn rgba(self, colors: &markhor_theme::Colors) -> markhor_theme::Rgba {
        match self {
            Ink::Red => colors.c(&colors.traffic_close),
            Ink::Blue => colors.c(&colors.accent),
            Ink::Green => colors.c(&colors.traffic_max),
            Ink::Black => colors.c(&colors.text),
        }
    }
    const ALL: [Ink; 4] = [Ink::Red, Ink::Blue, Ink::Green, Ink::Black];
}

fn highlight_rgba(colors: &markhor_theme::Colors) -> markhor_theme::Rgba {
    colors.c(&colors.traffic_min).with_alpha(HIGHLIGHT_ALPHA)
}

/// One committed mark, in IMAGE coordinates (full resolution),
/// with the colour resolved when it was drawn. Preview paints
/// these under the fit-to-window scale transform; saving paints
/// the same ops at scale 1 — identical marks either way.
#[derive(Clone, PartialEq, Debug)]
enum DrawOp {
    Pen(Vec<(f64, f64)>, markhor_theme::Rgba),
    Highlight(Vec<(f64, f64)>, markhor_theme::Rgba),
    Rect(f64, f64, f64, f64, markhor_theme::Rgba),
    Arrow(f64, f64, f64, f64, markhor_theme::Rgba),
    Text(f64, f64, String, markhor_theme::Rgba),
}

impl DrawOp {
    fn tool(&self) -> Tool {
        match self {
            DrawOp::Pen(..) => Tool::Pen,
            DrawOp::Highlight(..) => Tool::Highlight,
            DrawOp::Rect(..) => Tool::Rect,
            DrawOp::Arrow(..) => Tool::Arrow,
            DrawOp::Text(..) => Tool::Text,
        }
    }

    /// Painted bounds in image coords, stroke width included.
    fn bounds(&self, style: &AnnotStyle) -> (f64, f64, f64, f64) {
        let pts_bounds = |pts: &[(f64, f64)], half: f64| {
            let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
            for (x, y) in pts {
                x0 = x0.min(*x);
                y0 = y0.min(*y);
                x1 = x1.max(*x);
                y1 = y1.max(*y);
            }
            if pts.is_empty() {
                return (0.0, 0.0, 0.0, 0.0);
            }
            (x0 - half, y0 - half, x1 + half, y1 + half)
        };
        match self {
            DrawOp::Pen(pts, _) => pts_bounds(pts, style.line_w / 2.0),
            DrawOp::Highlight(pts, _) => pts_bounds(pts, style.highlight_w / 2.0),
            DrawOp::Rect(x0, y0, x1, y1, _) | DrawOp::Arrow(x0, y0, x1, y1, _) => {
                let half = if matches!(self, DrawOp::Arrow(..)) {
                    style.arrow_head / 2.0
                } else {
                    style.line_w / 2.0
                };
                (x0.min(*x1) - half, y0.min(*y1) - half, x0.max(*x1) + half, y0.max(*y1) + half)
            }
            DrawOp::Text(x, y, s, _) => {
                (*x, y - style.text_size, x + s.chars().count() as f64 * style.text_size * 0.6, *y)
            }
        }
    }

    /// Stable one-line description (markers / tests).
    fn describe(&self, style: &AnnotStyle) -> String {
        let (x0, y0, x1, y1) = self.bounds(style);
        let n = match self {
            DrawOp::Pen(pts, _) | DrawOp::Highlight(pts, _) => pts.len(),
            DrawOp::Text(_, _, s, _) => s.chars().count(),
            _ => 2,
        };
        format!("{} points={} bounds={:.0},{:.0},{:.0},{:.0}", self.tool().name(), n, x0, y0, x1, y1)
    }
}

/// Stroke/text sizes derived from Metrics tokens.
struct AnnotStyle {
    line_w: f64,
    highlight_w: f64,
    text_size: f64,
    arrow_head: f64,
    font: String,
}

fn annot_style(m: &markhor_theme::Metrics) -> AnnotStyle {
    AnnotStyle {
        // ~3.25 at the default 13pt font (was a literal 3.0).
        line_w: (m.font_size / 4.0).max(1.0),
        highlight_w: m.heading_font_size,
        text_size: m.heading_font_size,
        arrow_head: m.spacing_lg as f64,
        font: m.font_family.clone(),
    }
}

fn paint_stroke(ctx: &cairo::Context, pts: &[(f64, f64)], color: markhor_theme::Rgba, width: f64) {
    if pts.is_empty() {
        return;
    }
    markhor_render::set(ctx, color);
    ctx.set_line_width(width);
    ctx.set_line_cap(cairo::LineCap::Round);
    ctx.set_line_join(cairo::LineJoin::Round);
    ctx.move_to(pts[0].0, pts[0].1);
    for (x, y) in pts.iter().skip(1) {
        ctx.line_to(*x, *y);
    }
    if pts.len() == 1 {
        // Round cap turns a zero-length stroke into a dot.
        ctx.line_to(pts[0].0, pts[0].1);
    }
    let _ = ctx.stroke();
}

fn paint_op(ctx: &cairo::Context, op: &DrawOp, style: &AnnotStyle) {
    match op {
        DrawOp::Pen(pts, color) => paint_stroke(ctx, pts, *color, style.line_w),
        DrawOp::Highlight(pts, color) => paint_stroke(ctx, pts, *color, style.highlight_w),
        DrawOp::Rect(x0, y0, x1, y1, color) => {
            markhor_render::set(ctx, *color);
            ctx.set_line_width(style.line_w);
            ctx.rectangle(x0.min(*x1), y0.min(*y1), (x1 - x0).abs(), (y1 - y0).abs());
            let _ = ctx.stroke();
        }
        DrawOp::Arrow(x0, y0, x1, y1, color) => {
            markhor_render::set(ctx, *color);
            ctx.set_line_width(style.line_w);
            ctx.set_line_cap(cairo::LineCap::Round);
            ctx.move_to(*x0, *y0);
            ctx.line_to(*x1, *y1);
            let _ = ctx.stroke();
            let ang = (y1 - y0).atan2(x1 - x0);
            for da in [2.6, -2.6] {
                ctx.move_to(*x1, *y1);
                ctx.line_to(x1 + style.arrow_head * (ang + da).cos(), y1 + style.arrow_head * (ang + da).sin());
                let _ = ctx.stroke();
            }
        }
        DrawOp::Text(x, y, s, color) => {
            markhor_render::draw_text(ctx, *x, *y, &style.font, style.text_size, markhor_render::Weight::Semibold, *color, s);
        }
    }
}

/// Undo/redo stack with honest dirty tracking: any mutation
/// (push/undo/redo) marks unsaved; only a successful save clears
/// it. Undoing back to the saved state therefore still reads
/// "Unsaved" until the next save — conservative, never a lie.
#[derive(Default)]
struct OpStack {
    ops: Vec<DrawOp>,
    redo: Vec<DrawOp>,
    dirty: bool,
}

impl OpStack {
    fn push(&mut self, op: DrawOp) {
        self.ops.push(op);
        self.redo.clear();
        self.dirty = true;
    }
    fn undo(&mut self) -> bool {
        match self.ops.pop() {
            Some(op) => {
                self.redo.push(op);
                self.dirty = true;
                true
            }
            None => false,
        }
    }
    fn redo(&mut self) -> bool {
        match self.redo.pop() {
            Some(op) => {
                self.ops.push(op);
                self.dirty = true;
                true
            }
            None => false,
        }
    }
    fn mark_saved(&mut self) {
        self.dirty = false;
    }
}

/// Toolbar/canvas geometry derived from Metrics tokens.
/// Defaults: pad=16 (spacing_lg), gap=8 (spacing_sm),
/// top=12 (spacing_md), toolbar_h=26 (button_height),
/// canvas_oy=50, status_h=26, chrome_h=92.
struct AnnotLayout {
    pad: i32,
    gap: i32,
    top: i32,
    canvas_oy: i32,
    status_h: i32,
    chrome_h: i32,
}

fn annot_layout(m: &markhor_theme::Metrics) -> AnnotLayout {
    let top = m.spacing_md;
    let canvas_oy = top + m.button_height + m.spacing_md;
    let status_h = m.button_height;
    AnnotLayout {
        pad: m.spacing_lg,
        gap: m.spacing_sm,
        top,
        canvas_oy,
        status_h,
        // canvas top + gap above the status line + status + bottom pad
        chrome_h: canvas_oy + m.spacing_sm + status_h + m.spacing_sm,
    }
}

/// Toolbar button width from the label and font token (the
/// button helper takes an explicit width; there is no measure
/// API). ~0.6em average glyph advance + spacing_lg padding.
fn annot_btn_w(label: &str, m: &markhor_theme::Metrics) -> i32 {
    (label.chars().count() as f64 * m.font_size * 0.72 + (2 * m.row_padding_x + 8) as f64).ceil() as i32
}

/// Narrowest window that fits the whole toolbar on one row:
/// tools | undo redo | 4 swatches | Copy Save Done, with
/// spacing_lg between groups and pad on both ends.
/// 809 at default metrics.
fn annot_min_width(m: &markhor_theme::Metrics) -> i32 {
    let l = annot_layout(m);
    let tools: i32 = Tool::ALL.iter().map(|t| annot_btn_w(t.label(), m)).sum::<i32>()
        + l.gap * (Tool::ALL.len() as i32 - 1);
    let undo_redo = annot_btn_w("Undo", m) + l.gap + annot_btn_w("Redo", m);
    let swatches = Ink::ALL.len() as i32 * m.button_height
        + m.spacing_xs * (Ink::ALL.len() as i32 - 1);
    let right = annot_btn_w("Copy", m) + annot_btn_w("Save", m) + annot_btn_w("Done", m) + 2 * l.gap;
    l.pad * 2 + tools + m.spacing_lg + undo_redo + m.spacing_lg + swatches + m.spacing_lg + right
}

/// One placed toolbar control: (action, x, y, w). Height is
/// always button_height. Pure geometry, unit-tested for
/// non-overlap at every width.
fn toolbar_placements(w: i32, m: &markhor_theme::Metrics) -> Vec<(&'static str, i32, i32, i32)> {
    let l = annot_layout(m);
    // (action, width, gap-before) in draw order; group gaps
    // are spacing_lg, in-group gaps spacing_sm (swatches
    // spacing_xs, as before).
    let mut items: Vec<(&'static str, i32, i32)> = Vec::new();
    for (i, tool) in Tool::ALL.iter().enumerate() {
        items.push((tool.action(), annot_btn_w(tool.label(), m), if i == 0 { 0 } else { l.gap }));
    }
    for (i, label) in ["Undo", "Redo"].iter().enumerate() {
        items.push((if i == 0 { "undo" } else { "redo" }, annot_btn_w(label, m), if i == 0 { m.spacing_lg } else { l.gap }));
    }
    for (i, ink) in Ink::ALL.iter().enumerate() {
        items.push((ink.action(), m.button_height, if i == 0 { m.spacing_lg } else { m.spacing_xs }));
    }
    for (i, label) in ["Copy", "Save", "Done"].iter().enumerate() {
        let act = match *label { "Copy" => "copy", "Save" => "save", _ => "done" };
        items.push((act, annot_btn_w(label, m), if i == 0 { m.spacing_lg } else { l.gap }));
    }
    let max_bw = (w - 2 * l.pad).max(1);
    if w >= annot_min_width(m) {
        // Wide: one row, Copy/Save/Done right-anchored
        // (the pre-v0.0.27 layout, unchanged).
        let mut out = Vec::new();
        let mut x = l.pad;
        for (act, bw, gap_before) in &items[..items.len() - 3] {
            x += gap_before;
            out.push((*act, x, l.top, *bw));
            x += bw;
        }
        let right_w: i32 = items[items.len() - 3..].iter().map(|(_, bw, _)| bw).sum::<i32>() + 2 * l.gap;
        let mut rx = w - l.pad - right_w;
        for (act, bw, _) in &items[items.len() - 3..] {
            out.push((*act, rx, l.top, *bw));
            rx += bw + l.gap;
        }
        out
    } else {
        // Narrow (v0.0.27): flow left-to-right, wrapping to
        // a new row (button_height + gap) whenever the next
        // control would pass the right pad. Controls never
        // overlap; a control wider than the window shrinks
        // to fit (its label truncates in the button).
        let mut out = Vec::new();
        let (mut x, mut y) = (l.pad, l.top);
        for (act, bw, gap_before) in &items {
            let bw = (*bw).min(max_bw);
            let mut nx = if x == l.pad { x } else { x + gap_before };
            if nx + bw > w - l.pad && x != l.pad {
                y += m.button_height + l.gap;
                nx = l.pad;
            }
            out.push((*act, nx, y, bw));
            x = nx + bw;
        }
        out
    }
}

fn toolbar_rows(w: i32, m: &markhor_theme::Metrics) -> usize {
    let l = annot_layout(m);
    toolbar_placements(w, m)
        .iter()
        .map(|(_, _, y, _)| (y - l.top) / (m.button_height + l.gap) + 1)
        .max()
        .unwrap_or(1) as usize
}

/// Layout for a concrete window width: extra toolbar rows
/// push the canvas (and chrome) down by one row pitch each.
fn annot_layout_for(w: i32, m: &markhor_theme::Metrics) -> AnnotLayout {
    let mut l = annot_layout(m);
    let extra = (toolbar_rows(w, m) as i32 - 1).max(0) * (m.button_height + l.gap);
    l.canvas_oy += extra;
    l.chrome_h += extra;
    l
}

/// Fit scale: shrink to fit, never upscale (small images 1:1).
fn fit_scale(iw: i32, ih: i32, avail_w: i32, avail_h: i32) -> f64 {
    if iw <= 0 || ih <= 0 {
        return 1.0;
    }
    ((avail_w.max(1) as f64) / iw as f64)
        .min((avail_h.max(1) as f64) / ih as f64)
        .min(1.0)
}

/// Default window size for an image: displayed image + padding /
/// chrome, capped at ANNOT_MAX_W x ANNOT_MAX_H, at least the
/// toolbar width. E.g. defaults: 1920x1080 -> 1200x749 (61%),
/// 800x600 -> 832x692 (100%), 400x300 -> 809x392 (100%).
fn annot_window_size(iw: i32, ih: i32, m: &markhor_theme::Metrics) -> (i32, i32) {
    let l = annot_layout(m);
    let scale = fit_scale(iw, ih, ANNOT_MAX_W - 2 * l.pad, ANNOT_MAX_H - l.chrome_h);
    let disp_w = (iw as f64 * scale).round() as i32;
    let disp_h = (ih as f64 * scale).round() as i32;
    let w = (disp_w + 2 * l.pad).max(annot_min_width(m)).min(ANNOT_MAX_W);
    let h = (disp_h + l.chrome_h).min(ANNOT_MAX_H);
    (w, h)
}

/// Where the image lands in a w x h window: (origin_x, origin_y,
/// displayed_w, displayed_h, scale). Centred in the canvas area.
fn canvas_geom(w: i32, h: i32, iw: i32, ih: i32, m: &markhor_theme::Metrics) -> (f64, f64, f64, f64, f64) {
    let l = annot_layout_for(w, m);
    let avail_w = (w - 2 * l.pad).max(1);
    let avail_h = (h - l.chrome_h).max(1);
    let scale = fit_scale(iw, ih, avail_w, avail_h);
    let disp_w = iw as f64 * scale;
    let disp_h = ih as f64 * scale;
    let ox = (w as f64 - disp_w) / 2.0;
    let oy = l.canvas_oy as f64 + (avail_h as f64 - disp_h) / 2.0;
    (ox, oy, disp_w, disp_h, scale)
}

/// Window point -> image coords, or None outside the image.
fn to_image(x: i32, y: i32, geom: (f64, f64, f64, f64, f64), iw: i32, ih: i32) -> Option<(f64, f64)> {
    let (ox, oy, _, _, scale) = geom;
    let ix = (x as f64 - ox) / scale;
    let iy = (y as f64 - oy) / scale;
    if ix >= 0.0 && iy >= 0.0 && ix < iw as f64 && iy < ih as f64 {
        Some((ix, iy))
    } else {
        None
    }
}

/// Window point -> image coords clamped to the image (drag
/// tracking when the pointer leaves the canvas mid-stroke).
fn to_image_clamped(x: i32, y: i32, geom: (f64, f64, f64, f64, f64), iw: i32, ih: i32) -> (f64, f64) {
    let (ox, oy, _, _, scale) = geom;
    let ix = ((x as f64 - ox) / scale).clamp(0.0, (iw - 1).max(0) as f64);
    let iy = ((y as f64 - oy) / scale).clamp(0.0, (ih - 1).max(0) as f64);
    (ix, iy)
}

/// A rect/arrow drag counts as a mark once it moves at least
/// spacing_xs screen px on either axis (image coords, so the
/// threshold scales with the fit). Pure horizontal/vertical
/// arrows count — the old both-axes test rejected them.
fn drag_is_mark(dx: f64, dy: f64, scale: f64, m: &markhor_theme::Metrics) -> bool {
    let min = m.spacing_xs as f64 / scale.max(0.01);
    dx.abs() >= min || dy.abs() >= min
}

fn status_line(tool: Tool, ink: Ink, count: usize, dirty: bool, scale: f64) -> String {
    let marks = markhor_core::count_noun(count, "mark", "marks");
    let saved = if dirty { "Unsaved changes" } else { "Saved" };
    let zoom = if scale < 0.999 {
        format!(" · {}%", (scale * 100.0).round() as i32)
    } else {
        String::new()
    };
    format!("{} · {} · {} · {}{}", tool.label(), ink.name(), marks, saved, zoom)
}

/// Paint image + ops at full resolution over the real file.
/// Returns true only when the PNG was actually written.
fn save_annotated_image(img: &cairo::ImageSurface, ops: &[DrawOp], path: &PathBuf, m: &markhor_theme::Metrics) -> bool {
    let (iw, ih) = (img.width(), img.height());
    let style = annot_style(m);
    let Ok(out) = cairo::ImageSurface::create(cairo::Format::ARgb32, iw, ih) else { return false };
    {
        let ctx = cairo::Context::new(&out).unwrap();
        let _ = ctx.set_source_surface(img, 0.0, 0.0);
        let _ = ctx.paint();
        for op in ops {
            paint_op(&ctx, op, &style);
        }
    }
    out.flush();
    let ok = std::fs::File::create(path)
        .and_then(|mut f| out.write_to_png(&mut f).map_err(std::io::Error::other))
        .is_ok();
    if ok {
        println!("SCREENSHOT_ANNOTATED {}", path.display());
        println!("SCREENSHOT_ANNOTATE_SAVED count={} path={}", ops.len(), path.display());
    } else {
        println!("SCREENSHOT_ERROR could not save annotated image {}", path.display());
    }
    ok
}

struct AnnotState {
    tool: Tool,
    ink: Ink,
    stack: OpStack,
    /// In-progress pen/highlight stroke (image coords).
    stroke: Option<(Tool, Vec<(f64, f64)>)>,
    /// In-progress rect/arrow drag: x0, y0, x1, y1 (image coords).
    drag: Option<(f64, f64, f64, f64)>,
    text_anchor: Option<(f64, f64)>,
    text_buf: String,
    text_c: usize,
}

impl AnnotState {
    fn new() -> Self {
        AnnotState {
            tool: Tool::Pen,
            ink: Ink::Red,
            stack: OpStack::default(),
            stroke: None,
            drag: None,
            text_anchor: None,
            text_buf: String::new(),
            text_c: 0,
        }
    }

    fn push_op(&mut self, op: DrawOp, m: &markhor_theme::Metrics) {
        let style = annot_style(m);
        println!("SCREENSHOT_ANNOTATE_OP tool={} count={} {}", op.tool().name(), self.stack.ops.len() + 1, op.describe(&style));
        self.stack.push(op);
    }

    /// Commit any in-progress text entry as a mark.
    fn commit_text(&mut self, colors: &markhor_theme::Colors, m: &markhor_theme::Metrics) {
        if let Some((ax, ay)) = self.text_anchor.take() {
            if !self.text_buf.is_empty() {
                let op = DrawOp::Text(ax, ay, std::mem::take(&mut self.text_buf), self.ink.rgba(colors));
                self.push_op(op, m);
            } else {
                self.text_buf.clear();
            }
            self.text_c = 0;
        }
    }

    fn save(&mut self, img: &cairo::ImageSurface, path: &PathBuf, theme: &LiveTheme) -> bool {
        self.commit_text(&theme.theme.colors, &theme.metrics);
        if save_annotated_image(img, &self.stack.ops, path, &theme.metrics) {
            self.stack.mark_saved();
            true
        } else {
            false
        }
    }
}

/// One action path for toolbar buttons, menus and keys alike.
/// Returns true when the annotator should close.
#[allow(clippy::too_many_arguments)]
fn annot_action(
    act: &str,
    st: &mut AnnotState,
    img: &cairo::ImageSurface,
    path: &PathBuf,
    theme: &LiveTheme,
    conn: &markhor_x11::Conn,
    clip: &markhor_appkit::Clipboard,
) -> bool {
    if let Some(tool) = Tool::from_action(act) {
        st.tool = tool;
        println!("SCREENSHOT_ANNOTATE_TOOL tool={}", tool.name());
        return false;
    }
    if let Some(ink) = Ink::from_action(act) {
        st.ink = ink;
        println!("SCREENSHOT_ANNOTATE_COLOR color={}", ink.name());
        return false;
    }
    match act {
        "save" => {
            st.save(img, path, theme);
        }
        "copy" => {
            if st.save(img, path, theme) {
                copy_png_to_clipboard(path);
            }
        }
        "undo" => {
            if st.stack.undo() {
                println!("SCREENSHOT_ANNOTATE_UNDO count={}", st.stack.ops.len());
            }
        }
        "redo" => {
            if st.stack.redo() {
                println!("SCREENSHOT_ANNOTATE_REDO count={}", st.stack.ops.len());
            }
        }
        "done" => {
            // macOS Markup: Done saves. Stay open if the save
            // fails so the marks are not silently lost.
            if st.stack.dirty || st.text_anchor.is_some() {
                if !st.save(img, path, theme) {
                    return false;
                }
            }
            println!("SCREENSHOT_ANNOTATE_DONE saved=true count={}", st.stack.ops.len());
            return true;
        }
        "about" => {
            markhor_core::apps::launch(&["markhor-settings".into(), "--about-app".into(), "markhor-screenshot".into()]);
        }
        "edit:select-all" => {
            st.text_c = st.text_buf.len();
        }
        "edit:copy" | "edit:cut" => {
            if !st.text_buf.is_empty() {
                clip.set_text(conn, &st.text_buf.clone());
            }
            if act == "edit:cut" {
                st.text_buf.clear();
                st.text_c = 0;
            }
        }
        "edit:paste" => {
            if let Some(t) = clip.get_text(conn) {
                let t = t.replace('\n', " ");
                st.text_buf.insert_str(st.text_c.min(st.text_buf.len()), &t);
                st.text_c += t.len();
            }
        }
        _ => {}
    }
    false
}

fn annotate(conn: &markhor_x11::Conn, screen: usize, theme: &LiveTheme, path: PathBuf) {
    let _ = theme; // live theme is re-read below, as before
    let img = match std::fs::File::open(&path).ok().and_then(|mut f| cairo::ImageSurface::create_from_png(&mut f).ok()) {
        Some(i) => i,
        None => return,
    };
    let iw = img.width();
    let ih = img.height();
    let mut theme = LiveTheme::new();
    let (mut w, mut h) = annot_window_size(iw, ih, &theme.metrics);
    let root = markhor_x11::root(conn, screen);
    let win = match markhor_x11::create_window(conn, root, 90, 60, w as u16, h as u16, EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION | EventMask::KEY_PRESS | EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY, false) {
        Ok(w_) => w_,
        Err(_) => return,
    };
    markhor_appkit::advertise_wm_delete(conn, win);
    markhor_appkit::manual_close();
    markhor_x11::set_str_property(conn, win, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), "Annotate Screenshot");
    markhor_appkit::set_size_hints(conn, win, markhor_appkit::WindowSize::new(520, 380));
    // S13-252: distinct WM_CLASS from the chooser
    // (markhor-screenshot). The WM keys saved geometry by
    // class, so sharing one let the 760x480-capped chooser
    // overwrite the annotator's saved rect and the
    // annotator reopened shrunk.
    markhor_x11::set_str_property(conn, win, AtomEnum::WM_CLASS.into(), AtomEnum::STRING.into(), "markhor-screenshot-annotate\0markhor-screenshot-annotate\0");
    let _ = conn.map_window(win);
    let _ = conn.flush();
    let mut st = AnnotState::new();
    let mut hits = Hits::default();
    // v0.0.48 scene: backdrop / toolbar / canvas / status.
    // Tool and ink clicks repaint toolbar + status; pen and
    // drag motion the canvas only; committing or undoing a
    // mark toolbar + canvas + status; Save toolbar +
    // status; an unchanged frame paints/presents 0.
    let mut scene = markhor_render::scene::Scene::new();
    let mut hits_painted = false;
    let mut draw = |theme: &LiveTheme, hits: &mut Hits, st: &AnnotState, w: i32, h: i32, invalidate: bool| {
        if invalidate { scene.invalidate_present(); }
        let m = theme.metrics.clone();
        let t = theme.theme.clone();
        let l = annot_layout(&m);
        let style = annot_style(&m);
        let lf = annot_layout_for(w, &m);
        let status_y = h - m.spacing_sm - lf.status_h;
        let (_, _, _, _, scale) = canvas_geom(w, h, iw, ih, &m);
        use markhor_render::scene::Bounds;
        let ops_sig: Vec<String> = st.stack.ops.iter()
            .map(|op| format!("{}:{}", op.tool().name(), op.describe(&style))).collect();
        let stroke_sig = st.stroke.as_ref()
            .map(|(tool, pts)| format!("{}:{}:{:?}", tool.name(), pts.len(), pts.last()))
            .unwrap_or_default();
        let specs = vec![
            node_spec(theme.generation, &t.mode, 1, Bounds::new(0, 0, w, h), &|_| {}),
            node_spec(theme.generation, &t.mode, 2, Bounds::new(0, 0, w, lf.canvas_oy.min(h)), &|v| {
                v.str(st.tool.name()).str(st.ink.name())
                    .bool(st.stack.ops.is_empty()).bool(st.stack.redo.is_empty())
                    .bool(st.stack.dirty);
            }),
            node_spec(theme.generation, &t.mode, 3,
                Bounds::new(0, lf.canvas_oy.min(h), w, (status_y - lf.canvas_oy).max(0)), &|v| {
                v.str(&ops_sig.join(";")).str(&stroke_sig)
                    .str(&format!("{:?}", st.drag))
                    .str(&format!("{:?}", st.text_anchor)).str(&st.text_buf)
                    .str(st.ink.name()).f64(scale);
            }),
            node_spec(theme.generation, &t.mode, 4,
                Bounds::new(0, status_y.max(0), w, (h - status_y).max(0)), &|v| {
                v.str(&status_line(st.tool, st.ink, st.stack.ops.len(), st.stack.dirty, scale));
            }),
        ];
        let bg = t.colors.c(&t.colors.background);
        scene_frame(&mut scene, conn, win, w, h, &specs, &m, Some(bg), hits, &mut hits_painted,
            &mut |_id, ctx, hits| {
        hits.clear();
        {
            let ctx = ctx.clone();
            markhor_render::set(&ctx, t.colors.c(&t.colors.background));
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
            // Toolbar from the pure placement geometry:
            // one row with Copy/Save/Done right-anchored
            // when wide enough, wrapped rows below the
            // one-row width (v0.0.27) — never overlapping.
            for (act, bx, by, bw) in toolbar_placements(w, &m) {
                if let Some(tool) = Tool::from_action(act) {
                    markhor_appkit::button(&ctx, hits, bx, by, bw, tool.label(), st.tool == tool, act, &m, &t);
                } else if let Some(ink) = Ink::from_action(act) {
                    let size = bw;
                    let (cx, cy) = (bx as f64 + size as f64 / 2.0, by as f64 + size as f64 / 2.0);
                    let r = size as f64 / 2.0 - m.spacing_xs as f64 / 2.0;
                    markhor_render::set(&ctx, ink.rgba(&t.colors));
                    ctx.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
                    let _ = ctx.fill();
                    if st.ink == ink {
                        markhor_render::set(&ctx, t.colors.c(&t.colors.text));
                        ctx.set_line_width(m.focus_ring_width);
                        ctx.arc(cx, cy, r + m.focus_ring_inset as f64, 0.0, std::f64::consts::TAU);
                        let _ = ctx.stroke();
                    }
                    hits.push(bx, by, size, size, act);
                } else if act == "undo" || act == "redo" {
                    let (label, enabled) = if act == "undo" {
                        ("Undo", !st.stack.ops.is_empty())
                    } else {
                        ("Redo", !st.stack.redo.is_empty())
                    };
                    markhor_appkit::button_state(
                        &ctx, hits, bx, by, bw, label, false, act,
                        markhor_appkit::ControlState { disabled: !enabled, ..Default::default() },
                        &m, &t,
                    );
                } else {
                    let label = match act { "copy" => "Copy", "save" => "Save", _ => "Done" };
                    // Save is highlighted exactly when there
                    // is something unsaved to save.
                    markhor_appkit::button(&ctx, hits, bx, by, bw, label, act == "save" && st.stack.dirty, act, &m, &t);
                }
            }
            // Canvas: image fit to the area, ops painted in
            // image coords under the scale transform.
            let (ox, oy, disp_w, disp_h, scale) = canvas_geom(w, h, iw, ih, &m);
            ctx.save().unwrap();
            ctx.rectangle(ox, oy, disp_w, disp_h);
            ctx.clip();
            ctx.translate(ox, oy);
            ctx.scale(scale, scale);
            let _ = ctx.set_source_surface(&img, 0.0, 0.0);
            let _ = ctx.paint();
            for op in &st.stack.ops {
                paint_op(&ctx, op, &style);
            }
            if let Some((tool, pts)) = &st.stroke {
                let op = if *tool == Tool::Highlight {
                    DrawOp::Highlight(pts.clone(), highlight_rgba(&t.colors))
                } else {
                    DrawOp::Pen(pts.clone(), st.ink.rgba(&t.colors))
                };
                paint_op(&ctx, &op, &style);
            }
            if let Some((x0, y0, x1, y1)) = st.drag {
                let op = if st.tool == Tool::Arrow {
                    DrawOp::Arrow(x0, y0, x1, y1, st.ink.rgba(&t.colors))
                } else {
                    DrawOp::Rect(x0, y0, x1, y1, st.ink.rgba(&t.colors))
                };
                paint_op(&ctx, &op, &style);
            }
            if let Some((ax, ay)) = st.text_anchor {
                markhor_render::draw_text(&ctx, ax, ay, &style.font, style.text_size, markhor_render::Weight::Semibold, st.ink.rgba(&t.colors), &format!("{}▏", st.text_buf));
            }
            ctx.restore().unwrap();
            markhor_render::set(&ctx, t.colors.c(&t.colors.border));
            ctx.set_line_width(m.focus_ring_width);
            ctx.rectangle(ox, oy, disp_w, disp_h);
            let _ = ctx.stroke();
            // Status line.
            let status_y = h - m.spacing_sm - l.status_h;
            markhor_render::draw_text_box_vcenter(
                &ctx, l.pad as f64, status_y as f64, (w - 2 * l.pad) as f64, l.status_h as f64,
                &m.font_family, m.small_font_size, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                &status_line(st.tool, st.ink, st.stack.ops.len(), st.stack.dirty, scale),
                false,
            );
        }
            });
    };
    draw(&theme, &mut hits, &st, w, h, false);
    let (mut ctx_menu, clip) = markhor_appkit::menu_and_clipboard(conn);
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("File".into(), vec![("Save".into(), "save".into()), ("Copy Image".into(), "copy".into()), ("Done".into(), "done".into())]),
        ("Edit".into(), vec![
            ("Undo".into(), "undo".into()),
            ("Redo".into(), "redo".into()),
            ("Cut".into(), "edit:cut".into()),
            ("Copy".into(), "edit:copy".into()),
            ("Paste".into(), "edit:paste".into()),
            ("Select All".into(), "edit:select-all".into()),
        ]),
        ("View".into(), vec![
            ("Undo".into(), "undo".into()),
            ("Redo".into(), "redo".into()),
            ("Save".into(), "save".into()),
            ("Copy Image".into(), "copy".into()),
        ]),
        ("Tools".into(), vec![
            ("Pen".into(), "tool:pen".into()),
            ("Highlight".into(), "tool:highlight".into()),
            ("Rectangle".into(), "tool:rect".into()),
            ("Arrow".into(), "tool:arrow".into()),
            ("Text".into(), "tool:text".into()),
            ("-".into(), "-".into()),
            ("Red".into(), "color:red".into()),
            ("Blue".into(), "color:blue".into()),
            ("Green".into(), "color:green".into()),
            ("Black".into(), "color:black".into()),
        ]),
        ("Help".into(), vec![("About Screenshot".into(), "about".into())]),
    ];
    markhor_appkit::appmenu::publish(conn, win, &menubar);
    let (_, _, _, _, scale) = canvas_geom(w, h, iw, ih, &theme.metrics);
    println!("SCREENSHOT_ANNOTATE_READY {} width={} height={} image={}x{} scale={:.3}", path.display(), w, h, iw, ih, scale);
    println!("SCREENSHOT_ANNOTATE_LAYOUT width={} rows={}", w, toolbar_rows(w, &theme.metrics));
    loop {
        if theme.poll() {
            draw(&theme, &mut hits, &st, w, h, false);
        }
        let Some(event) = markhor_appkit::poll_event(conn) else {
            if markhor_appkit::take_close_request().is_some() {
                // Same contract as Done: save the marks, stay
                // open if the save fails.
                if annot_action("done", &mut st, &img, &path, &theme, conn, &clip) {
                    let _ = conn.destroy_window(win);
                    let _ = conn.flush();
                    return;
                }
                draw(&theme, &mut hits, &st, w, h, false);
            }
            continue;
        };
        clip.handle_event(conn, &event);
        // Context menu + panel menu-bar dispatch (same actions
        // as the toolbar buttons).
        let mut menu_action: Option<String> = None;
        if ctx_menu.is_open() {
            match ctx_menu.handle_event(conn, &event) {
                markhor_appkit::menu::Outcome::Action(a) => menu_action = Some(a),
                markhor_appkit::menu::Outcome::Closed | markhor_appkit::menu::Outcome::Consumed => {
                    draw(&theme, &mut hits, &st, w, h, false);
                    continue;
                }
                markhor_appkit::menu::Outcome::Ignored => {}
            }
        }
        if menu_action.is_none() {
            menu_action = markhor_appkit::appmenu::action_for(conn, &menubar, &event);
        }
        if let Some(action) = menu_action {
            if annot_action(&action, &mut st, &img, &path, &theme, conn, &clip) {
                let _ = conn.destroy_window(win);
                let _ = conn.flush();
                return;
            }
            draw(&theme, &mut hits, &st, w, h, false);
            let _ = conn.flush();
            continue;
        }
        match event {
            Event::Expose(e) => {
                if e.window == win && e.count == 0 {
                    draw(&theme, &mut hits, &st, w, h, true);
                }
            }
            Event::ConfigureNotify(e) => {
                if e.window == win {
                    w = e.width as i32;
                    h = e.height as i32;
                    println!("SCREENSHOT_ANNOTATE_LAYOUT width={} rows={}", w, toolbar_rows(w, &theme.metrics));
                    draw(&theme, &mut hits, &st, w, h, false);
                }
            }
            Event::ButtonPress(e) => {
                if e.detail == 3 {
                    use markhor_appkit::MenuItem;
                    let mut items: Vec<MenuItem> = Tool::ALL
                        .iter()
                        .map(|t| MenuItem::checked(t.label(), t.action(), st.tool == *t))
                        .collect();
                    items.push(MenuItem::separator());
                    items.extend(Ink::ALL.iter().map(|i| {
                        MenuItem::checked(
                            &format!("{} Ink", i.name().to_uppercase_first()),
                            i.action(),
                            st.ink == *i,
                        )
                    }));
                    items.push(MenuItem::separator());
                    items.push(if st.stack.ops.is_empty() {
                        MenuItem::disabled("Undo", "undo")
                    } else {
                        MenuItem::new("Undo", "undo")
                    });
                    items.push(if st.stack.redo.is_empty() {
                        MenuItem::disabled("Redo", "redo")
                    } else {
                        MenuItem::new("Redo", "redo")
                    });
                    items.push(MenuItem::new("Save", "save"));
                    items.push(MenuItem::new("Copy Image", "copy"));
                    items.push(MenuItem::new("Done", "done"));
                    ctx_menu.open(conn, e.root_x as i32, e.root_y as i32, items);
                    println!("SCREENSHOT_MENU");
                } else if e.detail == 1 {
                    let (x, y) = (e.event_x as i32, e.event_y as i32);
                    let hit = hits.at(x, y).filter(|act| !hits.is_disabled(act));
                    if let Some(act) = hit {
                        if annot_action(&act, &mut st, &img, &path, &theme, conn, &clip) {
                            let _ = conn.destroy_window(win);
                            let _ = conn.flush();
                            return;
                        }
                    } else {
                        let geom = canvas_geom(w, h, iw, ih, &theme.metrics);
                        if let Some((cx, cy)) = to_image(x, y, geom, iw, ih) {
                            match st.tool {
                                Tool::Pen | Tool::Highlight => st.stroke = Some((st.tool, vec![(cx, cy)])),
                                Tool::Rect | Tool::Arrow => st.drag = Some((cx, cy, cx, cy)),
                                Tool::Text => {
                                    st.commit_text(&theme.theme.colors.clone(), &theme.metrics.clone());
                                    st.text_anchor = Some((cx, cy));
                                }
                            }
                        }
                    }
                    draw(&theme, &mut hits, &st, w, h, false);
                }
            }
            Event::MotionNotify(e) => {
                if st.stroke.is_some() || st.drag.is_some() {
                    let geom = canvas_geom(w, h, iw, ih, &theme.metrics);
                    let (cx, cy) = to_image_clamped(e.event_x as i32, e.event_y as i32, geom, iw, ih);
                    if let Some((_, pts)) = &mut st.stroke {
                        pts.push((cx, cy));
                    }
                    if let Some(d) = &mut st.drag {
                        d.2 = cx;
                        d.3 = cy;
                    }
                    draw(&theme, &mut hits, &st, w, h, false);
                }
            }
            Event::ButtonRelease(e) => {
                if e.detail == 1 {
                    let colors = theme.theme.colors.clone();
                    if let Some((tool, pts)) = st.stroke.take() {
                        let op = if tool == Tool::Highlight {
                            DrawOp::Highlight(pts, highlight_rgba(&colors))
                        } else {
                            DrawOp::Pen(pts, st.ink.rgba(&colors))
                        };
                        st.push_op(op, &theme.metrics.clone());
                    }
                    if let Some((x0, y0, x1, y1)) = st.drag.take() {
                        let (_, _, _, _, scale) = canvas_geom(w, h, iw, ih, &theme.metrics);
                        if drag_is_mark(x1 - x0, y1 - y0, scale, &theme.metrics) {
                            let op = if st.tool == Tool::Arrow {
                                DrawOp::Arrow(x0, y0, x1, y1, st.ink.rgba(&colors))
                            } else {
                                DrawOp::Rect(x0, y0, x1, y1, st.ink.rgba(&colors))
                            };
                            st.push_op(op, &theme.metrics.clone());
                        }
                    }
                    draw(&theme, &mut hits, &st, w, h, false);
                }
            }
            Event::KeyPress(e) => {
                let state = u16::from(e.state);
                if state & 64 != 0 && state & 4 != 0 {
                    // Cmd = Super+Ctrl; Shift makes 'Z' for redo.
                    if let Some(Key::Char(c)) = decode_key(e.detail, state) {
                        let act = match c {
                            's' | 'S' => Some("save"),
                            'z' => Some("undo"),
                            'Z' | 'y' | 'Y' => Some("redo"),
                            'c' | 'C' => Some("copy"),
                            'q' | 'Q' => Some("done"),
                            _ => None,
                        };
                        if let Some(act) = act {
                            if annot_action(act, &mut st, &img, &path, &theme, conn, &clip) {
                                let _ = conn.destroy_window(win);
                                let _ = conn.flush();
                                return;
                            }
                        }
                        draw(&theme, &mut hits, &st, w, h, false);
                    }
                } else if st.text_anchor.is_some() {
                    // Typing: tool shortcuts are inert here.
                    if let Some(key) = decode_key(e.detail, state) {
                        match key {
                            Key::Enter => {
                                let colors = theme.theme.colors.clone();
                                st.commit_text(&colors, &theme.metrics.clone());
                            }
                            Key::Escape => {
                                st.text_anchor = None;
                                st.text_buf.clear();
                                st.text_c = 0;
                            }
                            _ => {
                                edit_line(&mut st.text_buf, &mut st.text_c, &key);
                            }
                        }
                        draw(&theme, &mut hits, &st, w, h, false);
                    }
                } else if let Some(key) = decode_key(e.detail, state) {
                    match key {
                        Key::Escape => {
                            st.stroke = None;
                            st.drag = None;
                        }
                        Key::Char(c) => {
                            if let Some(tool) = Tool::from_shortcut(c) {
                                st.tool = tool;
                                println!("SCREENSHOT_ANNOTATE_TOOL tool={}", tool.name());
                            }
                        }
                        _ => {}
                    }
                    draw(&theme, &mut hits, &st, w, h, false);
                }
            }
            _ => {}
        }
        let _ = conn.flush();
    }
}

/// "red" -> "Red" for context-menu ink labels.
trait UpperFirst {
    fn to_uppercase_first(&self) -> String;
}

impl UpperFirst for str {
    fn to_uppercase_first(&self) -> String {
        let mut chars = self.chars();
        match chars.next() {
            Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
            None => String::new(),
        }
    }
}

// --- Region / window selection -----------------------------------------------

fn select_and_save(conn: &markhor_x11::Conn, screen: usize, theme: &LiveTheme, cfg: &ShotCfg, window_mode: bool) {
    let Some(snap) = snapshot_screen(conn, screen) else {
        println!("SCREENSHOT_ERROR no snapshot available");
        return;
    };
    let (sw, sh) = (snap.width(), snap.height());
    let root = markhor_x11::root(conn, screen);
    let Some((visual, colormap)) = markhor_x11::argb_visual(conn, screen) else { return };
    let win = match markhor_x11::create_argb_window(conn, screen, root, 0, 0, sw as u16, sh as u16, visual, colormap, EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION | EventMask::KEY_PRESS | EventMask::EXPOSURE, true) {
        Ok(w) => w,
        Err(_) => return,
    };
    markhor_appkit::mark_above(conn, win);
    let _ = conn.map_window(win);
    let _ = conn.flush();
    // S11-002: the override-redirect overlay was never
    // focused or grabbed, so Escape went to the app beneath
    // and region capture could not be cancelled. Grab
    // keyboard (retrying a racing grab) + pointer, like
    // every screenshot tool; released on every exit.
    for _ in 0..20 {
        if let Ok(c) = conn.grab_keyboard(false, win, Time::CURRENT_TIME,
            GrabMode::ASYNC, GrabMode::ASYNC)
        {
            if c.reply().map(|r| r.status == GrabStatus::SUCCESS).unwrap_or(false) {
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let _ = conn.grab_pointer(false, win,
        EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION,
        GrabMode::ASYNC, GrabMode::ASYNC, win, 0u32, Time::CURRENT_TIME);
    let _ = conn.set_input_focus(InputFocus::PARENT, win, Time::CURRENT_TIME);
    let _ = conn.flush();
    let mut drag: Option<(i32, i32, i32, i32)> = None;
    let mut hover_win: Option<(i32, i32, i32, i32)> = None;
    // v0.0.48 scene: dimmed-snapshot backdrop / selection.
    // Drag or window-hover motion repaints the selection
    // node only; motion that does not change the selection
    // paints/presents 0.
    let mut scene = markhor_render::scene::Scene::new();
    let mut hits_painted = false;
    let mut render = |drag: &Option<(i32, i32, i32, i32)>, hover: &Option<(i32, i32, i32, i32)>, invalidate: bool| {
        if invalidate { scene.invalidate_present(); }
        let m = theme.metrics.clone();
        // hover is (x,y,w,h); the painter wants corners.
        let sel = if window_mode {
            hover.map(|(x, y, w, h)| (x, y, x + w, y + h))
        } else { *drag };
        use markhor_render::scene::Bounds;
        let mut specs = vec![
            node_spec(theme.generation, &theme.theme.mode, 1, Bounds::new(0, 0, sw, sh), &|v| {
                v.bool(window_mode);
            }),
        ];
        if let Some((x0, y0, x1, y1)) = sel {
            let (rx, ry) = (x0.min(x1), y0.min(y1));
            let (rw, rh) = ((x1 - x0).abs(), (y1 - y0).abs());
            // Expanded for the outline + dimension label.
            specs.push(node_spec(theme.generation, &theme.theme.mode, 2,
                Bounds::new(rx - 2, ry - 26, rw + 4, rh + 28), &|v| {
                    v.i32(x0).i32(y0).i32(x1).i32(y1).bool(window_mode);
                }));
        }
        scene_frame(&mut scene, conn, win, sw, sh, &specs, &m, None,
            &mut Hits::default(), &mut hits_painted, &mut |id, ctx, _hits| {
        {
            let ctx = ctx.clone();
            if id == 1 {
                let _ = ctx.set_source_surface(&snap, 0.0, 0.0);
                let _ = ctx.paint();
                markhor_render::set(&ctx, markhor_theme::Rgba::rgb("#000000").with_alpha(0.35));
                ctx.rectangle(0.0, 0.0, sw as f64, sh as f64);
                let _ = ctx.fill();
            }
            if let Some((x0, y0, x1, y1)) = sel {
                let (rx, ry) = (x0.min(x1), y0.min(y1));
                let (rw, rh) = ((x1 - x0).abs(), (y1 - y0).abs());
                ctx.save().unwrap();
                ctx.rectangle(rx as f64, ry as f64, rw as f64, rh as f64);
                ctx.clip();
                let _ = ctx.set_source_surface(&snap, 0.0, 0.0);
                let _ = ctx.paint();
                ctx.restore().unwrap();
                // R271: accent outline (was hard-coded
                // blue) + dimension pill in both modes.
                let (fill, ink) = theme.theme.colors.accent_pair();
                markhor_render::set(&ctx, fill);
                ctx.set_line_width(2.0);
                ctx.rectangle(rx as f64, ry as f64, rw as f64, rh as f64);
                let _ = ctx.stroke();
                {
                    let label = markhor_core::fmt_dimensions(rw.max(0) as u64, rh.max(0) as u64);
                    let label_h = 20;
                    let ly = markhor_appkit::capture_label_y(ry, rh, sh, label_h);
                    let lw = markhor_render::text_ink(&ctx, &theme.metrics.font_family, theme.metrics.small_font_size, markhor_render::Weight::Semibold, &label).2 + 16.0;
                    markhor_render::fill_rounded(&ctx, rx as f64, ly as f64, lw, label_h as f64, 10.0, fill);
                    markhor_render::draw_text_box_vcenter(&ctx, rx as f64, ly as f64, lw, label_h as f64, &theme.metrics.font_family, theme.metrics.small_font_size, markhor_render::Weight::Semibold, ink, &label, true);
                }
            }
        }
            });
    };
    render(&drag, &hover_win, false);
    loop {
        let Some(event) = markhor_appkit::poll_event(conn) else { continue };
        match event {
            Event::Expose(_) => render(&drag, &hover_win, true),
            Event::MotionNotify(e) => {
                let (x, y) = (e.event_x as i32, e.event_y as i32);
                if window_mode {
                    hover_win = window_at(conn, screen, x, y, win);
                    render(&drag, &hover_win, false);
                } else if let Some(d) = &mut drag {
                    d.2 = x;
                    d.3 = y;
                    render(&drag, &hover_win, false);
                }
            }
            Event::ButtonPress(e) => {
                if e.detail == 3 {
                    let _ = conn.ungrab_keyboard(Time::CURRENT_TIME);
                    let _ = conn.ungrab_pointer(Time::CURRENT_TIME);
                    let _ = conn.destroy_window(win);
                    let _ = conn.flush();
                    println!("SCREENSHOT_CANCELLED");
                    return;
                }
                if e.detail == 1 {
                    if window_mode {
                        // Click point is truth, not a possibly
                        // stale hover (no motion before click).
                        let target = window_at(conn, screen,
                            e.event_x as i32, e.event_y as i32, win)
                            .or(hover_win);
                        if let Some((x, y, w, h)) = target {
                            finish_capture(conn, screen, theme, cfg, &snap, x, y, w, h, win);
                            return;
                        }
                    } else {
                        drag = Some((e.event_x as i32, e.event_y as i32, e.event_x as i32, e.event_y as i32));
                    }
                }
            }
            Event::ButtonRelease(e) => {
                if e.detail == 1 && !window_mode {
                    if let Some((x0, y0, x1, y1)) = drag.take() {
                        let (rx, ry) = (x0.min(x1), y0.min(y1));
                        let (rw, rh) = ((x1 - x0).abs(), (y1 - y0).abs());
                        if rw > 4 && rh > 4 {
                            finish_capture(conn, screen, theme, cfg, &snap, rx, ry, rw, rh, win);
                            return;
                        }
                    }
                    render(&drag, &hover_win, false);
                }
            }
            Event::KeyPress(e) => {
                if e.detail == 9 {
                    // Escape cancels.
                    let _ = conn.ungrab_keyboard(Time::CURRENT_TIME);
                    let _ = conn.ungrab_pointer(Time::CURRENT_TIME);
                    let _ = conn.destroy_window(win);
                    let _ = conn.flush();
                    println!("SCREENSHOT_CANCELLED");
                    return;
                }
            }
            _ => {}
        }
        let _ = conn.flush();
    }
}

fn finish_capture(conn: &markhor_x11::Conn, screen: usize, theme: &LiveTheme, cfg: &ShotCfg, snap: &cairo::ImageSurface, x: i32, y: i32, w: i32, h: i32, overlay_win: Window) {
    let _ = conn.ungrab_keyboard(Time::CURRENT_TIME);
    let _ = conn.ungrab_pointer(Time::CURRENT_TIME);
    let _ = conn.destroy_window(overlay_win);
    let _ = conn.flush();
    if let Some(img) = crop(snap, x, y, w, h) {
        maybe_draw_pointer(conn, screen, cfg, &img, x, y);
        if let Some(path) = save_surface(&img, cfg) {
            println!("SCREENSHOT_SAVED {}", path.display());
        markhor_core::play_ui_sound("screenshot");
            after_capture(cfg, &path);
            if cfg.show_thumbnail {
                show_thumbnail(conn, screen, theme, img, &path);
            }
        }
    }
}

/// Topmost window rect containing (x, y), walking the root's
/// children top-down (query_tree returns bottom-to-top order).
/// S11-003 BLOCKER: our own fullscreen overlay is the topmost
/// window, so window capture ALWAYS returned the full screen.
/// Excluded now: the overlay itself, unviewable windows, the
/// desktop window (type or name), and the compositor overlay.
fn window_at(conn: &markhor_x11::Conn, screen: usize, x: i32, y: i32,
             exclude: Window) -> Option<(i32, i32, i32, i32)> {
    let root = markhor_x11::root(conn, screen);
    let atoms = markhor_x11::Atoms::load(conn).ok()?;
    let comp_overlay = markhor_render::overlay_window(conn, root, &atoms);
    let tree = conn.query_tree(root).ok()?.reply().ok()?;
    for &child in tree.children.iter().rev() {
        if child == exclude || child == comp_overlay {
            continue;
        }
        let viewable = conn.get_window_attributes(child).ok()
            .and_then(|c| c.reply().ok())
            .map(|a| a.map_state == MapState::VIEWABLE)
            .unwrap_or(false);
        if !viewable {
            continue;
        }
        if markhor_x11::get_cardinals(conn, child, atoms.net_wm_window_type)
            .contains(&atoms.net_wm_window_type_desktop)
        {
            continue;
        }
        if matches!(markhor_x11::get_text_property(conn, child,
                AtomEnum::WM_NAME.into(), &atoms).as_deref(),
            Some("markhor-desktop") | Some("markhor-saver"))
        {
            continue;
        }
        if let Ok(geom) = conn.get_geometry(child) {
            if let Ok(g) = geom.reply() {
                if let Ok(trans) = conn.translate_coordinates(child, root, 0, 0) {
                    if let Ok(t) = trans.reply() {
                        let (wx, wy) = (t.dst_x as i32, t.dst_y as i32);
                        let (ww, wh) = (g.width as i32, g.height as i32);
                        if ww > 30 && wh > 30 && x >= wx && x < wx + ww && y >= wy && y < wy + wh {
                            // Clip to the screen so the crop is real.
                            let (sw, sh) = markhor_x11::screen_size(conn, screen);
                            let x0 = wx.max(0);
                            let y0 = wy.max(0);
                            let x1 = (wx + ww).min(sw as i32);
                            let y1 = (wy + wh).min(sh as i32);
                            if x1 > x0 && y1 > y0 {
                                return Some((x0, y0, x1 - x0, y1 - y0));
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

// --- Chooser -------------------------------------------------------------------
//
// S13-254: the chooser used fixed pixel geometry (cards at
// y=84 h=92, label/subtitle 20px apart, OPTIONS/Timer/Save
// rows at fixed y, timer buttons at fixed x=90+i*64, Save
// fixed 94 wide) and ConfigureNotify never redrew, so at
// 520x380 with 20pt text the card labels overlapped their
// subtitles, OPTIONS/Timer overlapped the Off button, the
// 5s/10s buttons were painted over, and Thumbnail/Save ran
// off the right edge (stale 560-wide layout in a 520 window).
//
// The layout below is computed from the live metrics and the
// actual window size: line boxes are real pixel lines
// (text_line_px), card labels wrap to two lines when they
// cannot fit one, subtitles show only when they fit, the
// Copy/Thumbnail toggles wrap to their own row when the
// timer row cannot hold them, and when the full layout
// (title + section labels) cannot fit the height, the
// redundant in-window title/section labels drop (the title
// bar already says Screenshot; every control is labelled)
// so all controls stay visible, un-overlapped, inside the
// window at 520x380/20pt and at the 500x360 minimum.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ChooserLayout {
    pad: i32,
    compact: bool,
    title_y: Option<i32>,
    card_y: i32,
    card_w: i32,
    card_h: i32,
    card_pad: i32,
    icon: i32,
    label_lines: i32,
    show_sub: bool,
    options_label_y: Option<i32>,
    timer_y: i32,
    /// Toggle row: == timer_y when one row holds everything.
    toggle_y: i32,
    save_label_y: Option<i32>,
    field_y: i32,
    status_y: i32,
    status_lines: i32,
    /// Scene band boundaries (partition of the height).
    options_band_y: i32,
    save_band_y: i32,
    content_bottom: i32,
}

/// Conservative text-width estimate (px) for layout decisions
/// made before a cairo context exists: 0.55em average glyph
/// at 96dpi. The painter re-measures and clamps, so an
/// underestimate ellipsises a button label instead of
/// overlapping (never the reverse).
fn est_text_w(text: &str, size_pt: f64) -> i32 {
    (text.chars().count() as f64 * size_pt * 96.0 / 72.0 * 0.55).ceil() as i32
}

fn chooser_layout(w: i32, h: i32, m: &markhor_theme::Metrics) -> ChooserLayout {
    let line = |size: f64| markhor_appkit::text_line_px(size, m.line_height_factor);
    let title_line = line(m.title_font_size);
    let label_line = line(m.font_size);
    let small_line = line(m.small_font_size);
    let btn_h = m.button_height.max(1);
    let field_h = m.field_height.max(1);

    // One attempt at a given density; `compact` tightens
    // padding/icon/gaps, `title`/`labels` keep the in-window
    // title / section labels when the height affords them.
    let attempt = |compact: bool, title: bool, labels: bool, status_lines: i32| -> ChooserLayout {
        let pad = if compact { m.spacing_lg } else { m.spacing_xl }.max(8);
        let inner = (w - 2 * pad).max(1);
        let gap = m.spacing_md.max(4);
        let card_w = ((inner - 2 * gap) / 3).max(1);
        let card_pad = if compact { 10 } else { m.spacing_md }.max(6);
        let card_inner = (card_w - 2 * card_pad).max(1);
        // Label wraps to two lines ("Select / Region") when
        // one line cannot hold the longest label; subtitle
        // only when it fits one line inside the card.
        let label_lines = if est_text_w("Select Region", m.font_size) <= card_inner { 1 } else { 2 };
        let show_sub = label_lines == 1
            && est_text_w("Click a window", m.small_font_size) <= card_inner;
        let icon = if compact { 28 } else { 30 };
        let card_h = card_pad + icon + m.spacing_xs.max(2)
            + label_lines * label_line
            + if show_sub { small_line } else { 0 }
            + card_pad;
        let title_y = if title { Some(pad) } else { None };
        let card_y = if title {
            pad + title_line + m.spacing_md.max(4)
        } else {
            pad
        };
        let section_gap = if compact { m.spacing_md } else { m.spacing_lg }.max(6);
        let mut y = card_y + card_h + section_gap;
        let options_label_y = if !labels { None } else {
            let v = y;
            y += small_line + m.spacing_xs.max(2);
            Some(v)
        };
        let timer_y = y;
        // Can one row hold Timer + 3 delay buttons + both
        // toggles at this font/width?
        let est_btn = |label: &str| (est_text_w(label, m.font_size)
            + 2 * m.row_padding_x).max(56);
        let one_row_w = est_text_w("Timer", m.font_size) + gap
            + est_btn("Off") + m.spacing_sm + est_btn("5s")
            + m.spacing_sm + est_btn("10s")
            + m.spacing_lg
            + est_btn("Copy to Clipboard") + m.spacing_sm
            + est_btn("Thumbnail");
        let toggle_y = if one_row_w <= inner {
            timer_y
        } else {
            timer_y + btn_h + m.spacing_sm.max(4)
        };
        y = toggle_y + btn_h + section_gap;
        let save_label_y = if !labels { None } else {
            let v = y;
            y += small_line + m.spacing_xs.max(2);
            Some(v)
        };
        let field_y = y;
        let status_y = field_y + field_h + m.spacing_sm.max(4);
        let content_bottom = status_y + status_lines * small_line;
        ChooserLayout {
            pad,
            compact,
            title_y,
            card_y,
            card_w,
            card_h,
            card_pad,
            icon,
            label_lines,
            show_sub,
            options_label_y,
            timer_y,
            toggle_y,
            save_label_y,
            field_y,
            status_y,
            status_lines,
            options_band_y: (options_label_y.unwrap_or(timer_y) - section_gap / 2).max(0),
            save_band_y: (save_label_y.unwrap_or(field_y) - section_gap / 2).max(0),
            content_bottom,
        }
    };

    let full = attempt(false, true, true, 2);
    if full.content_bottom + m.spacing_md <= h {
        return full;
    }
    // Tight density but keep the title (760x480 at 20pt:
    // dropping it there would leave a slab of empty space).
    let titled = attempt(true, true, false, 2);
    if titled.content_bottom + m.spacing_sm <= h {
        return titled;
    }
    let compact = attempt(true, false, false, 2);
    if compact.content_bottom + m.spacing_sm <= h {
        return compact;
    }
    // Minimum window (500x360) at maximum text: one status
    // line (ellipsised) keeps every control inside.
    attempt(true, false, false, 1)
}

fn chooser(conn: &markhor_x11::Conn, screen: usize, _theme: &LiveTheme) {
    let root = markhor_x11::root(conn, screen);
    // Content ends ~350: 380 tall, not 430 with an empty
    // band; capped so maximising cannot slab it either.
    let win = markhor_x11::create_window(conn, root, 220, 120, 560, 380, EventMask::BUTTON_PRESS | EventMask::KEY_PRESS | EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY, false).expect("chooser window");
    let (w, h) = (560, 380);
    markhor_appkit::set_size_hints(conn, win,
        markhor_appkit::WindowSize::capped(500, 360, 760, 480));
    markhor_appkit::advertise_wm_delete(conn, win);
    markhor_x11::set_str_property(conn, win, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), "Screenshot");
    markhor_x11::set_str_property(conn, win, AtomEnum::WM_CLASS.into(), AtomEnum::STRING.into(), "markhor-screenshot\0markhor-screenshot\0");
    let _ = conn.map_window(win);
    let _ = conn.flush();
    let mut theme = LiveTheme::new();
    let mut cfg = load_cfg();
    let mut folder = cfg.save_folder.clone();
    let mut folder_c = folder.chars().count();
    let mut focus_folder = false;
    let mut last = String::new();
    let mut hits = Hits::default();
    let mut w = w;
    let mut h = h;
    // v0.0.48 scene: backdrop / capture modes / options /
    // save-folder + status. Folder typing repaints the
    // save node only; option toggles options + save (the
    // status line); an unchanged frame paints/presents 0.
    let mut scene = markhor_render::scene::Scene::new();
    let mut hits_painted = false;
    // One cache for the chooser's life: it was rebuilt
    // inside the painter, re-resolving and re-decoding
    // every mode icon on every repaint.
    let mut icons = markhor_render::IconCache::new(&theme.theme.icon_theme.clone());
    let mut draw = |theme: &LiveTheme, hits: &mut Hits, cfg: &ShotCfg, folder: &str, folder_c: usize, focus: bool, last: &str, w: i32, h: i32, invalidate: bool| {
        if invalidate { scene.invalidate_present(); }
        let m = theme.metrics.clone();
        let t = theme.theme.clone();
        let caret = markhor_appkit::caret_visible(&m, markhor_appkit::monotonic_ms());
        // S13-254: geometry from live metrics + actual size.
        let l = chooser_layout(w, h, &m);
        use markhor_render::scene::Bounds;
        let specs = vec![
            node_spec(theme.generation, &t.mode, 1, Bounds::new(0, 0, w, h), &|v| {
                v.i32(w).i32(h);
            }),
            node_spec(theme.generation, &t.mode, 2,
                Bounds::new(0, 0, w, l.options_band_y.min(h)), &|v| {
                v.i32(w).i32(h);
            }),
            node_spec(theme.generation, &t.mode, 3,
                Bounds::new(0, l.options_band_y.min(h), w,
                    (l.save_band_y - l.options_band_y).max(0).min(h)), &|v| {
                v.i32(w).i32(h)
                    .u64(cfg.delay_secs as u64).bool(cfg.copy_to_clipboard)
                    .bool(cfg.show_thumbnail);
            }),
            node_spec(theme.generation, &t.mode, 4,
                Bounds::new(0, l.save_band_y.min(h), w, (h - l.save_band_y).max(0)), &|v| {
                v.i32(w).i32(h)
                    .str(folder).u64(folder_c as u64).bool(focus)
                    .bool(caret && focus).str(last);
            }),
        ];
        let bg = t.colors.c(&t.colors.background);
        scene_frame(&mut scene, conn, win, w, h, &specs, &m, Some(bg), hits, &mut hits_painted,
            &mut |_id, ctx, hits| {
        hits.clear();
        {
            let ctx = ctx.clone();
            markhor_render::set(&ctx, t.colors.c(&t.colors.background));
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
            if let Some(title_y) = l.title_y {
                heading(&ctx, l.pad, title_y, &m, &t, "Screenshot");
            }
            let modes: [(&str, &str, &str, &str); 3] = [
                ("full", "Full Screen", "Entire display", "accessories-screenshot"),
                ("region", "Select Region", "Drag to select", "edit-select"),
                ("window", "Select Window", "Click a window", "preferences-system-windows"),
            ];
            icons.set_theme(&t.icon_theme);
            let label_line = markhor_appkit::text_line_px(m.font_size, m.line_height_factor);
            let mut x = l.pad;
            for (act, label, sub, icon) in modes {
                markhor_render::fill_rounded(&ctx, x as f64, l.card_y as f64, l.card_w as f64, l.card_h as f64, m.card_radius, t.colors.c(&t.colors.surface).with_alpha(0.85));
                icons.draw_icon(&ctx, icon, "", (x + l.card_pad) as f64, (l.card_y + l.card_pad) as f64, l.icon as f64);
                let label_y = l.card_y + l.card_pad + l.icon + m.spacing_xs.max(2);
                // Wraps inside the card (two lines at large
                // text) instead of ellipsising over the
                // subtitle; subtitle only when layout fits it.
                markhor_render::draw_text_multiline(&ctx, (x + l.card_pad) as f64, label_y as f64, (l.card_w - 2 * l.card_pad).max(1) as f64, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), label, l.label_lines, false);
                if l.show_sub {
                    markhor_render::draw_text_box(&ctx, (x + l.card_pad) as f64, (label_y + label_line) as f64, (l.card_w - 2 * l.card_pad).max(1) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), sub, false);
                }
                hits.push(x, l.card_y, l.card_w, l.card_h, act);
                x += l.card_w + m.spacing_md.max(4);
            }
            if let Some(y) = l.options_label_y {
                markhor_render::draw_text(&ctx, l.pad as f64, y as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), "Options");
            }
            // Timer label vertically centred on its buttons;
            // buttons measured, laid out after the label —
            // never at fixed x under the label (S13-254).
            let timer_w = markhor_render::text_size(&ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, "Timer").0.ceil() as i32;
            markhor_render::draw_text_box_vcenter(&ctx, l.pad as f64, l.timer_y as f64, timer_w as f64, m.button_height as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), "Timer", false);
            let mut bx = l.pad + timer_w + m.spacing_md.max(4);
            for secs in [0u32, 5, 10] {
                let label = if secs == 0 { "Off".to_string() } else { format!("{}s", secs) };
                let bw = markhor_appkit::button_width(&ctx, &label, &m).max(56);
                markhor_appkit::button(&ctx, hits, bx, l.timer_y, bw, &label, cfg.delay_secs == secs, &format!("delay:{}", secs), &m, &t);
                bx += bw + m.spacing_sm.max(4);
            }
            let timer_end = bx - m.spacing_sm.max(4);
            // Measured toggle widths. One-row layout right-
            // aligns them, clamped so they can never overlap
            // the timer buttons or leave the window (a label
            // ellipsises inside its button instead); wrapped
            // layout left-aligns them on their own row.
            let thumb_w = markhor_appkit::button_width(&ctx, "Thumbnail", &m);
            let copy_w = markhor_appkit::button_width(&ctx, "Copy to Clipboard", &m);
            if l.toggle_y == l.timer_y {
                let avail = (w - l.pad - timer_end - m.spacing_lg.max(8)).max(1);
                let (copy_w, thumb_w) = if copy_w + m.spacing_sm + thumb_w <= avail {
                    (copy_w, thumb_w)
                } else {
                    let thumb_w = thumb_w.min(avail / 2).max(1);
                    ((avail - m.spacing_sm - thumb_w).max(1), thumb_w)
                };
                let thumb_x = w - l.pad - thumb_w;
                markhor_appkit::button(&ctx, hits, thumb_x - m.spacing_sm - copy_w, l.toggle_y, copy_w, "Copy to Clipboard", cfg.copy_to_clipboard, "opt:copy", &m, &t);
                markhor_appkit::button(&ctx, hits, thumb_x, l.toggle_y, thumb_w, "Thumbnail", cfg.show_thumbnail, "opt:thumb", &m, &t);
            } else {
                let avail = (w - 2 * l.pad).max(1);
                let (copy_w, thumb_w) = if copy_w + m.spacing_sm + thumb_w <= avail {
                    (copy_w, thumb_w)
                } else {
                    let thumb_w = thumb_w.min(avail / 2).max(1);
                    ((avail - m.spacing_sm - thumb_w).max(1), thumb_w)
                };
                markhor_appkit::button(&ctx, hits, l.pad, l.toggle_y, copy_w, "Copy to Clipboard", cfg.copy_to_clipboard, "opt:copy", &m, &t);
                markhor_appkit::button(&ctx, hits, l.pad + copy_w + m.spacing_sm, l.toggle_y, thumb_w, "Thumbnail", cfg.show_thumbnail, "opt:thumb", &m, &t);
            }
            if let Some(y) = l.save_label_y {
                markhor_render::draw_text(&ctx, l.pad as f64, y as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), "Save To");
            }
            // Save measured; the field takes what remains —
            // neither runs off the right edge at large text.
            let save_w = markhor_appkit::button_width(&ctx, "Save", &m).max(72);
            let field_w = (w - 2 * l.pad - m.spacing_sm.max(4) - save_w).max(1);
            text_field(&ctx, hits, l.pad, l.field_y, field_w, folder, folder_c, focus, "Folder", "field:folder", &m, &t);
            // Button height is button_height, field is
            // field_height: centre the button on the field.
            let save_y = l.field_y + (m.field_height - m.button_height) / 2;
            markhor_appkit::button(&ctx, hits, w - l.pad - save_w, save_y, save_w, "Save", false, "savefolder", &m, &t);
            let status = if last.is_empty() {
                "Choose a capture mode above. Options are saved automatically."
            } else {
                last
            };
            markhor_render::draw_text_multiline(&ctx, l.pad as f64, l.status_y as f64, (w - 2 * l.pad).max(1) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), status, l.status_lines, false);
        }
            });
    };
    draw(&theme, &mut hits, &cfg, &folder, folder_c, focus_folder, &last, w, h, false);
    println!("SCREENSHOT_READY folder={} delay={} copy={}", cfg.save_folder, cfg.delay_secs, cfg.copy_to_clipboard);
    let (mut ctx_menu, clip) = markhor_appkit::menu_and_clipboard(conn);
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("File".into(), vec![
            ("Capture Full Screen".into(), "full".into()),
            ("Capture Region".into(), "region".into()),
            ("Capture Window".into(), "window".into()),
            ("-".into(), "-".into()),
            ("Save Options".into(), "savefolder".into()),
        ]),
        ("Edit".into(), vec![
            ("Cut".into(), "edit:cut".into()),
            ("Copy".into(), "edit:copy".into()),
            ("Paste".into(), "edit:paste".into()),
            ("-".into(), "-".into()),
            ("Select All".into(), "edit:select-all".into()),
        ]),
        ("View".into(), vec![
            ("Capture Full Screen".into(), "full".into()),
            ("Capture Region".into(), "region".into()),
            ("Capture Window".into(), "window".into()),
        ]),
        ("Options".into(), vec![
            ("Timer Off".into(), "delay:0".into()),
            ("Timer 5 Seconds".into(), "delay:5".into()),
            ("Timer 10 Seconds".into(), "delay:10".into()),
            ("-".into(), "-".into()),
            ("Copy to Clipboard".into(), "opt:copy".into()),
            ("Show Thumbnail".into(), "opt:thumb".into()),
            ("Show Pointer".into(), "opt:pointer".into()),
        ]),
        ("Help".into(), vec![("About Screenshot".into(), "about".into())]),
    ];
    let mut menubar = menubar;
    if ffmpeg_available() {
        menubar[0].1.insert(3, ("Record Screen / Stop".into(), "opt:record".into()));
    }
    markhor_appkit::appmenu::publish(conn, win, &menubar);
    let mut recording: Option<(std::process::Child, PathBuf)> = None;
    let mut edit_anchor: Option<usize> = None;
    loop {
        if theme.poll() {
            draw(&theme, &mut hits, &cfg, &folder, folder_c, focus_folder, &last, w, h, false);
        }
        let Some(event) = markhor_appkit::poll_event(conn) else { continue };
        clip.handle_event(conn, &event);
        let mut pending: Option<String> = None;
        if ctx_menu.is_open() {
            match ctx_menu.handle_event(conn, &event) {
                markhor_appkit::menu::Outcome::Action(a) => pending = Some(a),
                markhor_appkit::menu::Outcome::Closed | markhor_appkit::menu::Outcome::Consumed => {
                    draw(&theme, &mut hits, &cfg, &folder, folder_c, focus_folder, &last, w, h, false);
                    continue;
                }
                markhor_appkit::menu::Outcome::Ignored => {}
            }
        }
        if pending.is_none() {
            pending = markhor_appkit::appmenu::action_for(conn, &menubar, &event);
        }
        match event {
            Event::Expose(e) => {
                if e.window == win && e.count == 0 {
                    draw(&theme, &mut hits, &cfg, &folder, folder_c, focus_folder, &last, w, h, true);
                }
            }
            Event::ConfigureNotify(e) => {
                if e.window == win && (e.width as i32 != w || e.height as i32 != h) {
                    w = e.width as i32;
                    h = e.height as i32;
                    // S13-254: redraw at the new size — the
                    // old code kept the 560-wide layout (and
                    // hit list) in a 520-wide window, cutting
                    // Thumbnail/Save off the right edge.
                    draw(&theme, &mut hits, &cfg, &folder, folder_c, focus_folder, &last, w, h, true);
                }
            }
            Event::ButtonPress(e) => {
                if e.detail == 3 {
                    use markhor_appkit::MenuItem;
                    ctx_menu.open(conn, e.root_x as i32, e.root_y as i32, vec![
                        MenuItem::new("Capture Full Screen", "full"),
                        MenuItem::new("Capture Region", "region"),
                        MenuItem::new("Capture Window", "window"),
                        MenuItem::separator(),
                        MenuItem::new("Copy to Clipboard", "opt:copy"),
                        MenuItem::new("Show Thumbnail", "opt:thumb"),
                        MenuItem::new("Show Pointer", "opt:pointer"),
                    ]);
                    println!("SCREENSHOT_MENU");
                } else if e.detail == 1 {
                    pending = hits.at(e.event_x as i32, e.event_y as i32);
                    if pending.is_none() {
                        focus_folder = false;
                        draw(&theme, &mut hits, &cfg, &folder, folder_c, focus_folder, &last, w, h, false);
                    }
                }
            }
            Event::KeyPress(e) => {
                let state = u16::from(e.state);
                let cmd = state & 64 != 0 && state & 4 != 0; // Cmd = Super+Ctrl
                if let Some(key) = decode_key(e.detail, state) {
                    if cmd {
                        if let Key::Char(c) = key {
                            match c.to_ascii_lowercase() {
                                'a' => pending = Some("edit:select-all".into()),
                                'c' => pending = Some("edit:copy".into()),
                                'x' => pending = Some("edit:cut".into()),
                                'v' => pending = Some("edit:paste".into()),
                                'q' => return,
                                _ => {}
                            }
                        }
                    } else if focus_folder {
                        if key == Key::Enter {
                            pending = Some("savefolder".into());
                        } else if key == Key::Escape {
                            focus_folder = false;
                            draw(&theme, &mut hits, &cfg, &folder, folder_c, focus_folder, &last, w, h, false);
                        } else {
                            edit_anchor = None;
                            if edit_line(&mut folder, &mut folder_c, &key) {
                                draw(&theme, &mut hits, &cfg, &folder, folder_c, focus_folder, &last, w, h, false);
                            }
                        }
                    } else if let Key::Char(c) = key {
                        match c {
                            '1' => pending = Some("full".into()),
                            '2' => pending = Some("region".into()),
                            '3' => pending = Some("window".into()),
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
        if let Some(act) = pending {
            // Timer delay applies to every capture mode.
            let capture = matches!(act.as_str(), "full" | "region" | "window");
            if capture {
                let _ = conn.unmap_window(win);
                let _ = conn.flush();
                if cfg.delay_secs > 0 {
                    println!("SCREENSHOT_DELAY secs={}", cfg.delay_secs);
                    std::thread::sleep(std::time::Duration::from_secs(cfg.delay_secs as u64));
                } else {
                    std::thread::sleep(std::time::Duration::from_millis(120));
                }
            }
            match act.as_str() {
                "full" => {
                    if let Some(snap) = snapshot_screen(conn, screen) {
                        maybe_draw_pointer(conn, screen, &cfg, &snap, 0, 0);
                        if let Some(path) = save_surface(&snap, &cfg) {
                            last = format!("Saved {}", path.display());
                            println!("SCREENSHOT_SAVED {}", path.display());
        markhor_core::play_ui_sound("screenshot");
                            after_capture(&cfg, &path);
                            if cfg.show_thumbnail {
                                show_thumbnail(conn, screen, &theme, snap, &path);
                            }
                        }
                    }
                }
                "region" => {
                    select_and_save(conn, screen, &theme, &cfg, false);
                    last = "Region capture finished".into();
                }
                "window" => {
                    select_and_save(conn, screen, &theme, &cfg, true);
                    last = "Window capture finished".into();
                }
                "field:folder" => focus_folder = true,
                "savefolder" => {
                    cfg.save_folder = folder.clone();
                    save_cfg(&cfg);
                    last = format!("Save folder: {}", cfg.save_folder);
                }
                "opt:copy" => {
                    cfg.copy_to_clipboard = !cfg.copy_to_clipboard;
                    save_cfg(&cfg);
                    last = format!("Copy to clipboard: {}", if cfg.copy_to_clipboard { "on" } else { "off" });
                }
                "opt:thumb" => {
                    cfg.show_thumbnail = !cfg.show_thumbnail;
                    save_cfg(&cfg);
                    last = format!("Thumbnail: {}", if cfg.show_thumbnail { "on" } else { "off" });
                }
                "opt:pointer" => {
                    cfg.show_pointer = !cfg.show_pointer;
                    save_cfg(&cfg);
                    last = format!("Show pointer: {}", if cfg.show_pointer { "on" } else { "off" });
                }
                "opt:record" => {
                    if let Some((child, path)) = recording.take() {
                        let ok = stop_recording(child, &path);
                        last = if ok {
                            format!("Recording saved {}", path.display())
                        } else {
                            "Recording failed (no file written)".into()
                        };
                    } else {
                        match start_recording(conn, screen, &cfg, None) {
                            Ok((child, path)) => {
                                last = format!("Recording… choose Record Screen / Stop to finish ({})", path.display());
                                recording = Some((child, path));
                            }
                            Err(e) => last = e,
                        }
                    }
                }
                "about" => {
                    markhor_core::apps::launch(&["markhor-settings".into(), "--about-app".into(), "markhor-screenshot".into()]);
                }
                "edit:select-all" => {
                    edit_anchor = Some(0);
                    folder_c = folder.len();
                }
                "edit:copy" | "edit:cut" => {
                    let sel = edit_anchor.map(|a| (a.min(folder_c), a.max(folder_c))).filter(|(a, b)| a != b);
                    let (a, b) = sel.unwrap_or((0, folder.len()));
                    clip.set_text(conn, &folder[a..b].to_string());
                    if act == "edit:cut" {
                        folder.replace_range(a..b, "");
                        folder_c = a;
                        edit_anchor = None;
                    }
                }
                "edit:paste" => {
                    if let Some(t) = clip.get_text(conn) {
                        let t = t.replace('\n', " ");
                        folder.insert_str(folder_c.min(folder.len()), &t);
                        folder_c += t.len();
                    }
                }
                _ => {
                    if let Some(secs) = act.strip_prefix("delay:") {
                        cfg.delay_secs = secs.parse().unwrap_or(0);
                        save_cfg(&cfg);
                        last = format!("Timer: {}s", cfg.delay_secs);
                    }
                }
            }
            if capture {
                let _ = conn.map_window(win);
                let _ = conn.flush();
            }
            draw(&theme, &mut hits, &cfg, &folder, folder_c, focus_folder, &last, w, h, false);
        }
        let _ = conn.flush();
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map(|s| s.as_str()).unwrap_or("");
    let mut cfg = load_cfg();
    // --delay N / --copy overrides for headless captures.
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--delay" {
            if let Some(v) = args.get(i + 1) {
                cfg.delay_secs = v.parse().unwrap_or(0);
            }
        }
        if args[i] == "--copy" {
            cfg.copy_to_clipboard = true;
        }
        i += 1;
    }
    match mode {
        "--options" => {
            println!("SCREENSHOT_OPTIONS delay={} copy={} thumbnail={} pointer={} folder={}", cfg.delay_secs, cfg.copy_to_clipboard, cfg.show_thumbnail, cfg.show_pointer, cfg.save_folder);
        }
        "--set-delay" => {
            cfg.delay_secs = args.get(2).and_then(|v| v.parse().ok()).unwrap_or(0);
            save_cfg(&cfg);
            println!("SCREENSHOT_DELAY_SET secs={}", cfg.delay_secs);
        }
        "--set-pointer" => {
            cfg.show_pointer = args.get(2).map(|v| v == "on").unwrap_or(false);
            save_cfg(&cfg);
            println!("SCREENSHOT_POINTER_SET on={}", cfg.show_pointer);
        }
        "--record" => {
            // --record [secs]: record the full screen (default
            // 10 s, capped at 1 h) to the save folder.
            let secs = args
                .get(2)
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(10)
                .clamp(1, 3600);
            let (conn, screen) = markhor_x11::connect().expect("X connection");
            match start_recording(&conn, screen, &cfg, Some(secs)) {
                Ok((mut child, path)) => {
                    let deadline = std::time::Instant::now()
                        + std::time::Duration::from_secs(secs as u64 + 10);
                    loop {
                        match child.try_wait() {
                            Ok(Some(_)) => break,
                            Ok(None) if std::time::Instant::now() < deadline => {
                                std::thread::sleep(std::time::Duration::from_millis(100));
                            }
                            _ => {
                                stop_recording(child, &path);
                                break;
                            }
                        }
                    }
                    if path.metadata().map(|m| m.len() > 0).unwrap_or(false) {
                        println!("SCREENSHOT_RECORD_SAVED {}", path.display());
                    } else {
                        println!("SCREENSHOT_ERROR recording wrote no file (ffmpeg x11grab failed)");
                    }
                }
                Err(e) => println!("SCREENSHOT_ERROR {}", e),
            }
        }
        "--set-copy" => {
            cfg.copy_to_clipboard = args.get(2).map(|v| v == "on").unwrap_or(false);
            save_cfg(&cfg);
            println!("SCREENSHOT_COPY_SET on={}", cfg.copy_to_clipboard);
        }
        "--annotate" => {
            let Some(p) = args.get(2) else {
                println!("SCREENSHOT_ERROR usage: markhor-screenshot --annotate <png>");
                return;
            };
            let (conn, screen) = markhor_x11::connect().expect("X connection");
            let theme = LiveTheme::new();
            annotate(&conn, screen, &theme, PathBuf::from(p));
        }
        "--region-rect" => {
            // --region-rect x,y,w,h: headless region capture.
            let Some(spec) = args.get(2) else {
                println!("SCREENSHOT_ERROR usage: markhor-screenshot --region-rect x,y,w,h");
                return;
            };
            let nums: Vec<i32> = spec.split(',').filter_map(|v| v.parse().ok()).collect();
            if nums.len() != 4 {
                println!("SCREENSHOT_ERROR bad rect {}", spec);
                return;
            }
            if cfg.delay_secs > 0 {
                std::thread::sleep(std::time::Duration::from_secs(cfg.delay_secs as u64));
            }
            let (conn, screen) = markhor_x11::connect().expect("X connection");
            match snapshot_screen(&conn, screen).and_then(|snap| crop(&snap, nums[0], nums[1], nums[2], nums[3])) {
                Some(img) => match save_surface(&img, &cfg) {
                    Some(path) => {
                        println!("SCREENSHOT_SAVED {} width={} height={}", path.display(), nums[2], nums[3]);
                        markhor_core::play_ui_sound("screenshot");
                        after_capture(&cfg, &path);
                    }
                    None => println!("SCREENSHOT_ERROR could not save"),
                },
                None => println!("SCREENSHOT_ERROR no snapshot available"),
            }
        }
        "--full" | "--region" | "--window" => {
            if cfg.delay_secs > 0 {
                std::thread::sleep(std::time::Duration::from_secs(cfg.delay_secs as u64));
            }
            let (conn, screen) = markhor_x11::connect().expect("X connection");
            let theme = LiveTheme::new();
            match mode {
                "--full" => {
                    if let Some(snap) = snapshot_screen(&conn, screen) {
                        maybe_draw_pointer(&conn, screen, &cfg, &snap, 0, 0);
                        if let Some(path) = save_surface(&snap, &cfg) {
                            println!("SCREENSHOT_SAVED {}", path.display());
        markhor_core::play_ui_sound("screenshot");
                            after_capture(&cfg, &path);
                            if cfg.show_thumbnail && !args.iter().any(|a| a == "--no-thumb") {
                                show_thumbnail(&conn, screen, &theme, snap, &path);
                            }
                        }
                    } else {
                        println!("SCREENSHOT_ERROR no snapshot available");
                    }
                }
                "--region" => select_and_save(&conn, screen, &theme, &cfg, false),
                _ => select_and_save(&conn, screen, &theme, &cfg, true),
            }
        }
        _ => {
            let (conn, screen) = markhor_x11::connect().expect("X connection");
            let theme = LiveTheme::new();
            chooser(&conn, screen, &theme);
        }
    }
}

#[cfg(test)]
mod annotate_tests {
    use super::*;

    fn m() -> markhor_theme::Metrics {
        markhor_theme::Metrics::default()
    }

    #[test]
    fn record_args_cap_720p_even_dims() {
        let a = record_args(":0", 1920, 1080, None, false, std::path::Path::new("/tmp/x.mp4"));
        let joined = a.join(" ");
        assert!(joined.contains("min(1280,iw)"), "{}", joined);
        assert!(joined.contains("min(720,ih)"), "{}", joined);
        assert!(joined.contains("trunc(iw/2)*2"), "{}", joined);
        assert_eq!(expand_home("~"), markhor_core::home_dir());
    }

    #[test]
    fn fit_scale_shrinks_large_never_upscales_small() {
        // 1920x1080 into the max canvas 1168x768: width-bound.
        let s = fit_scale(1920, 1080, 1168, 768);
        assert!((s - 1168.0 / 1920.0).abs() < 1e-9);
        // Tall image: height-bound.
        let s = fit_scale(600, 2400, 1168, 768);
        assert!((s - 768.0 / 2400.0).abs() < 1e-9);
        // Small images stay 1:1.
        assert_eq!(fit_scale(400, 300, 1168, 768), 1.0);
        assert_eq!(fit_scale(1168, 768, 1168, 768), 1.0);
    }

    #[test]
    fn window_size_defaults() {
        // Documented proof geometry at default metrics.
        assert_eq!(annot_window_size(1920, 1080, &m()), (1200, 749));
        assert_eq!(annot_window_size(800, 600, &m()), (932, 692));
        // Small image: window is toolbar-width, image stays 1:1.
        assert_eq!(annot_window_size(400, 300, &m()), (932, 392)); // v0.0.31: base font 11 narrows toolbar
        assert_eq!(annot_min_width(&m()), 932);
    }

    #[test]
    fn coord_mapping_roundtrip_scaled() {
        // 1920x1080 in its default 1200x749 window.
        let (w, h) = annot_window_size(1920, 1080, &m());
        let geom = canvas_geom(w, h, 1920, 1080, &m());
        let (ox, oy, disp_w, disp_h, scale) = geom;
        assert!((ox - 16.0).abs() < 0.01, "ox={}", ox);
        assert!((oy - 50.0).abs() < 0.01, "oy={}", oy);
        assert!((disp_w - 1168.0).abs() < 0.01);
        assert!((disp_h - 657.0).abs() < 0.5);
        assert!((scale - 0.6083).abs() < 0.001);
        // Canvas centre maps to image centre.
        let (ix, iy) = to_image((ox + disp_w / 2.0) as i32, (oy + disp_h / 2.0) as i32, geom, 1920, 1080).unwrap();
        assert!((ix - 960.0).abs() < 2.0, "ix={}", ix);
        assert!((iy - 540.0).abs() < 2.0, "iy={}", iy);
        // Toolbar / outside points are not image points.
        assert!(to_image(20, 20, geom, 1920, 1080).is_none());
        assert!(to_image(w - 2, h - 2, geom, 1920, 1080).is_none());
        // Dragging past the edge clamps to the image bounds.
        let (cx, cy) = to_image_clamped(w + 500, -500, geom, 1920, 1080);
        assert_eq!((cx, cy), (1919.0, 0.0));
    }

    #[test]
    fn coord_mapping_small_image_centred_1_to_1() {
        let (w, h) = annot_window_size(400, 300, &m());
        let geom = canvas_geom(w, h, 400, 300, &m());
        let (ox, oy, disp_w, disp_h, scale) = geom;
        assert_eq!(scale, 1.0);
        assert_eq!((disp_w, disp_h), (400.0, 300.0));
        assert!((ox - 266.0).abs() < 0.01, "ox={}", ox);
        assert!((oy - 50.0).abs() < 0.01, "oy={}", oy);
        assert_eq!(to_image(266, 50, geom, 400, 300), Some((0.0, 0.0)));
    }

    #[test]
    fn undo_redo_stack_and_dirty() {
        let red = markhor_theme::Rgba(1.0, 0.0, 0.0, 1.0);
        let mut s = OpStack::default();
        assert!(!s.dirty && !s.undo() && !s.redo());
        s.push(DrawOp::Pen(vec![(0.0, 0.0), (10.0, 10.0)], red));
        s.push(DrawOp::Highlight(vec![(0.0, 20.0), (50.0, 20.0)], red));
        assert_eq!(s.ops.len(), 2);
        assert!(s.dirty);
        s.mark_saved();
        assert!(!s.dirty);
        assert!(s.undo());
        assert_eq!(s.ops.len(), 1);
        assert!(s.dirty, "undo after save is unsaved again");
        assert!(s.redo());
        assert_eq!(s.ops.len(), 2);
        // A fresh mark after undo clears the redo branch.
        assert!(s.undo());
        s.push(DrawOp::Rect(0.0, 0.0, 5.0, 5.0, red));
        assert!(!s.redo());
        assert_eq!(s.ops.len(), 2);
    }

    #[test]
    fn highlight_bounds_and_describe() {
        let style = annot_style(&m());
        assert_eq!(style.highlight_w, m().heading_font_size);
        let op = DrawOp::Highlight(
            vec![(100.0, 50.0), (300.0, 50.0)],
            markhor_theme::Rgba(1.0, 0.9, 0.0, HIGHLIGHT_ALPHA),
        );
        let half = style.highlight_w / 2.0;
        assert_eq!(op.bounds(&style), (100.0 - half, 50.0 - half, 300.0 + half, 50.0 + half));
        assert_eq!(op.describe(&style), "highlight points=2 bounds=94,44,306,56");
        assert_eq!(op.tool(), Tool::Highlight);
    }

    #[test]
    fn rect_bounds_normalise_and_arrow_threshold() {
        let style = annot_style(&m());
        let red = markhor_theme::Rgba(1.0, 0.0, 0.0, 1.0);
        // Dragged up-left: bounds still min/max ordered.
        let op = DrawOp::Rect(200.0, 150.0, 50.0, 40.0, red);
        let (x0, y0, x1, y1) = op.bounds(&style);
        assert!(x0 < 50.0 && y0 < 40.0 && x1 > 200.0 && y1 > 150.0);
        // Pure horizontal arrow counts; a 2px jiggle does not;
        // at 50% zoom the image-space threshold doubles.
        assert!(drag_is_mark(100.0, 0.0, 1.0, &m()));
        assert!(!drag_is_mark(2.0, 2.0, 1.0, &m()));
        assert!(!drag_is_mark(6.0, 0.0, 0.5, &m()));
        assert!(drag_is_mark(8.0, 0.0, 0.5, &m()));
    }

    #[test]
    fn tool_shortcuts_and_actions() {
        assert_eq!(Tool::from_shortcut('p'), Some(Tool::Pen));
        assert_eq!(Tool::from_shortcut('H'), Some(Tool::Highlight));
        assert_eq!(Tool::from_shortcut('r'), Some(Tool::Rect));
        assert_eq!(Tool::from_shortcut('a'), Some(Tool::Arrow));
        assert_eq!(Tool::from_shortcut('t'), Some(Tool::Text));
        assert_eq!(Tool::from_shortcut('x'), None);
        for tool in Tool::ALL {
            assert_eq!(Tool::from_action(tool.action()), Some(tool));
        }
        for ink in Ink::ALL {
            assert_eq!(Ink::from_action(ink.action()), Some(ink));
        }
    }

    #[test]
    fn status_line_reports_tool_count_saved_zoom() {
        assert_eq!(
            status_line(Tool::Highlight, Ink::Red, 3, true, 0.608),
            "Highlight · red · 3 marks · Unsaved changes · 61%"
        );
        assert_eq!(
            status_line(Tool::Pen, Ink::Blue, 1, false, 1.0),
            "Pen · blue · 1 mark · Saved"
        );
        assert_eq!(
            status_line(Tool::Text, Ink::Black, 0, false, 1.0),
            "Text · black · 0 marks · Saved"
        );
    }

    #[test]
    fn toolbar_wraps_without_overlap_below_one_row_width() {
        let m = m();
        // One row at/above the documented 809, Done
        // right-anchored at the pad.
        assert_eq!(toolbar_rows(932, &m), 1);
        assert_eq!(toolbar_rows(1280, &m), 1);
        let wide = toolbar_placements(1280, &m);
        let done = wide.iter().find(|(a, _, _, _)| *a == "done").unwrap();
        assert_eq!(done.1 + done.3, 1280 - 16);
        // Below 809 it wraps (700 -> 2 rows at defaults)
        // and the canvas moves down by the row pitch.
        assert_eq!(toolbar_rows(700, &m), 2);
        assert_eq!(annot_layout_for(700, &m).canvas_oy, 50 + 26 + 8);
        assert_eq!(annot_layout_for(1280, &m).canvas_oy, 50);
        // Every control present, inside the window, and
        // pairwise non-overlapping at every width.
        for w in (240..=1280).step_by(20) {
            let placed = toolbar_placements(w, &m);
            assert_eq!(placed.len(), 14, "width {}", w);
            for (act, x, y, bw) in &placed {
                assert!(*x >= 16 && x + bw <= w - 16, "{} at width {}: x={} bw={}", act, w, x, bw);
                assert!(*y >= 12, "{} at width {}", act, w);
            }
            for i in 0..placed.len() {
                for j in i + 1..placed.len() {
                    let (_, x1, y1, w1) = placed[i];
                    let (_, x2, y2, w2) = placed[j];
                    let overlap = x1 < x2 + w2 && x2 < x1 + w1 && y1 < y2 + m.button_height && y2 < y1 + m.button_height;
                    assert!(!overlap, "width {}: {:?} overlaps {:?}", w, placed[i], placed[j]);
                }
            }
        }
    }

    #[test]
    fn token_driven_layout_defaults() {
        let l = annot_layout(&m());
        assert_eq!((l.pad, l.gap, l.top, l.canvas_oy, l.status_h, l.chrome_h), (16, 8, 12, 50, 26, 92));
        assert_eq!(annot_btn_w("Pen", &m()), 52);
        assert_eq!(annot_btn_w("Highlight", &m()), 100);
        assert_eq!(annot_btn_w("Rectangle", &m()), 100);
        assert_eq!(annot_btn_w("Done", &m()), 60);
        let style = annot_style(&m());
        assert!((style.line_w - 2.75).abs() < 1e-9);
        assert_eq!(style.arrow_head, 16.0);
    }
    fn metrics_at(font_size: f64) -> markhor_theme::Metrics {
        let mut m = m();
        m.font_size = font_size;
        markhor_theme::derive_text_roles(&mut m, &[]);
        m
    }

    #[test]
    fn chooser_layout_520x380_at_20pt_fits_without_overlap() {
        // S13-254 audit geometry: 520x380, font_size 20
        // (Settings maximum).
        let m = metrics_at(20.0);
        let l = chooser_layout(520, 380, &m);
        assert!(l.compact, "full layout cannot fit 380px at 20pt");
        assert_eq!(l.label_lines, 2, "card labels wrap, not ellipsise/overlap");
        assert!(!l.show_sub);
        assert!(l.toggle_y > l.timer_y, "toggles wrap below the timer row");
        // Rows are ordered and disjoint.
        assert!(l.card_y + l.card_h <= l.timer_y);
        assert!(l.timer_y + m.button_height <= l.toggle_y);
        assert!(l.toggle_y + m.button_height <= l.field_y);
        assert!(l.field_y + m.field_height <= l.status_y);
        assert!(l.content_bottom <= 380, "bottom {} > 380", l.content_bottom);
        // Cards fill the width inside the padding.
        assert!(l.pad + 3 * l.card_w + 2 * m.spacing_md <= 520 - l.pad + 2);
        // Scene bands partition the height in order.
        assert!(0 < l.options_band_y && l.options_band_y < l.save_band_y);
        assert!(l.save_band_y < 380);
    }

    #[test]
    fn chooser_layout_minimum_and_default_and_large() {
        // Minimum window at maximum text still fits.
        let m20 = metrics_at(20.0);
        let l = chooser_layout(500, 360, &m20);
        assert!(l.content_bottom <= 360, "bottom {} > 360", l.content_bottom);
        assert!(l.toggle_y > l.timer_y);
        // Default size/font: full layout, subtitle, one
        // options row.
        let m11 = metrics_at(11.0);
        let l = chooser_layout(560, 380, &m11);
        assert!(!l.compact && l.title_y.is_some());
        assert_eq!(l.label_lines, 1);
        assert!(l.show_sub);
        assert_eq!(l.toggle_y, l.timer_y);
        assert!(l.content_bottom <= 380);
        // Maximised at 20pt: title returns (tight density),
        // labels fit one line with subtitles.
        let l = chooser_layout(760, 480, &m20);
        assert!(l.title_y.is_some(), "760x480 at 20pt keeps the title");
        assert_eq!(l.label_lines, 1);
        assert!(l.show_sub);
        assert!(l.content_bottom <= 480);
    }

    #[test]
    fn unique_shot_names_never_overwrite() {
        let dir = std::env::temp_dir()
            .join(format!("markhor-shot-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let name = "Screenshot 2026-12-20 at 18.00.00.png";
        let (a, _) = unique_shot_path(&dir, name).unwrap();
        let (b, _) = unique_shot_path(&dir, name).unwrap();
        let (c, _) = unique_shot_path(&dir, name).unwrap();
        assert!(a != b && b != c);
        assert!(b.to_string_lossy().ends_with(" 2.png"));
        assert!(c.to_string_lossy().ends_with(" 3.png"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn record_args_x11grab_shape() {
        let a = record_args(":99", 1280, 800, Some(10), true, std::path::Path::new("/tmp/r.mp4"));
        let j = a.join(" ");
        assert!(j.contains("-f x11grab"));
        assert!(j.contains("-video_size 1280x800"));
        assert!(j.contains("-draw_mouse 1"));
        assert!(j.contains("-t 10"));
        assert!(j.ends_with("/tmp/r.mp4"));
        // Unbounded (chooser toggle) has no -t; pointer off.
        let a = record_args(":0", 800, 600, None, false, std::path::Path::new("/tmp/r.mp4"));
        assert!(!a.iter().any(|x| x == "-t"));
        assert!(a.join(" ").contains("-draw_mouse 0"));
    }
}
