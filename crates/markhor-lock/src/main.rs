// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-lock — the lock screen. A full-screen window that grabs keyboard
//! and pointer and only releases on a verified password. Verification is
//! real: PAM (libpam FFI, service "login") first, with /sbin/unix_chkpwd
//! as a fallback path — both check the entered password against the
//! system password database. No hard-coded or test passwords exist here.

use std::ffi::{c_char, c_int, c_void, CString};
use std::sync::Mutex;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;

use markhor_theme::{LiveTheme, Rgba};

type Conn = markhor_x11::Conn;

// --- PAM FFI ---------------------------------------------------------------

#[repr(C)]
struct PamMessage {
    msg_style: c_int,
    msg: *const c_char,
}

#[repr(C)]
struct PamResponse {
    resp: *mut c_char,
    resp_retcode: c_int,
}

#[repr(C)]
struct PamConv {
    conv: Option<
        unsafe extern "C" fn(
            num_msg: c_int,
            msg: *mut *const PamMessage,
            resp: *mut *mut PamResponse,
            appdata_ptr: *mut c_void,
        ) -> c_int,
    >,
    appdata_ptr: *mut c_void,
}

extern "C" {
    fn pam_start(
        service: *const c_char,
        user: *const c_char,
        conv: *const PamConv,
        handle: *mut *mut c_void,
    ) -> c_int;
    fn pam_authenticate(handle: *mut c_void, flags: c_int) -> c_int;
    fn pam_acct_mgmt(handle: *mut c_void, flags: c_int) -> c_int;
    fn pam_end(handle: *mut c_void, status: c_int) -> c_int;
}

static PASSWORD: Mutex<String> = Mutex::new(String::new());

unsafe extern "C" fn conv_fn(
    num_msg: c_int,
    msg: *mut *const PamMessage,
    resp: *mut *mut PamResponse,
    _appdata: *mut c_void,
) -> c_int {
    // R26: a negative/absurd num_msg from a broken module
    // wrapped to a huge allocation; refuse instead.
    if num_msg <= 0 || num_msg > 32 || msg.is_null() || resp.is_null() {
        return 19; // PAM_BUF_ERR
    }
    let pw = PASSWORD.lock().unwrap().clone();
    let responses = libc_malloc_responses(num_msg as usize);
    if responses.is_null() {
        return 19; // PAM_BUF_ERR
    }
    for i in 0..num_msg as usize {
        let m = *msg.add(i);
        let style = (*m).msg_style;
        let r = responses.add(i);
        if style == 1 {
            // PAM_PROMPT_ECHO_OFF only. R26: echo-ON prompts
            // (username / OTP questions) were also answered
            // with the password, leaking it into a field the
            // module may echo or log; they get an empty answer.
            let cstr = CString::new(pw.clone()).unwrap_or_default();
            (*r).resp = cstr.into_raw();
        } else if style == 2 {
            (*r).resp = CString::default().into_raw();
        } else {
            (*r).resp = std::ptr::null_mut();
        }
        (*r).resp_retcode = 0;
    }
    *resp = responses;
    0 // PAM_SUCCESS
}

fn libc_malloc_responses(n: usize) -> *mut PamResponse {
    // pam_response array must be malloc'ed (PAM frees it). Link libc malloc
    // through the C library via a tiny extern.
    extern "C" {
        fn malloc(size: usize) -> *mut c_void;
    }
    let size = n * std::mem::size_of::<PamResponse>();
    let p = unsafe { malloc(size) } as *mut PamResponse;
    if !p.is_null() {
        unsafe {
            std::ptr::write_bytes(p, 0, n);
        }
    }
    p
}

fn verify_pam(user: &str, password: &str) -> PamOutcome {
    // Use the shipped "markhor" service (pam_unix only, installed by the
    // package at /etc/pam.d/markhor) when it exists. R8: the
    // fallback was "login", whose pam_nologin refuses an
    // already-logged-in user during boot/shutdown windows
    // (and in this VM, where /run/nologin exists) — correct
    // password, locked out forever. "common-auth" is the
    // Debian auth stack without nologin/session modules;
    // "login" only when neither exists. One service only:
    // trying several would multiply failure delays.
    let service = if std::path::Path::new("/etc/pam.d/markhor").exists() {
        "markhor"
    } else if std::path::Path::new("/etc/pam.d/common-auth").exists() {
        "common-auth"
    } else {
        "login"
    };
    verify_pam_service(user, password, service)
}

/// R8: PAM outcome class. The unix_chkpwd fallback used to
/// run on ANY PAM failure — bypassing faillock lockout and
/// expired-account refusal, since chkpwd only compares the
/// password. Fallback is now only for a broken/missing PAM
/// service (start failure, PAM_SYSTEM_ERR/SERVICE_ERR/
/// MODULE_UNKNOWN), never for a refused authentication.
#[derive(PartialEq, Debug)]
enum PamOutcome { Ok, Refused, Unavailable }

fn verify_pam_service(user: &str, password: &str, service_name: &str) -> PamOutcome {
    let dbg = std::env::var("MARKHOR_LOCK_DEBUG").is_ok();
    if dbg { eprintln!("[markhor-lock] pam service {} start", service_name); }
    *PASSWORD.lock().unwrap() = password.to_string();
    let service = CString::new(service_name).unwrap();
    let user_c = match CString::new(user) {
        Ok(u) => u,
        Err(_) => return PamOutcome::Refused,
    };
    let conv = PamConv {
        conv: Some(conv_fn),
        appdata_ptr: std::ptr::null_mut(),
    };
    let mut handle: *mut c_void = std::ptr::null_mut();
    let rc = unsafe { pam_start(service.as_ptr(), user_c.as_ptr(), &conv, &mut handle) };
    if rc != 0 || handle.is_null() {
        // R26: the password stayed in the global on this
        // path (only the success path cleared it).
        *PASSWORD.lock().unwrap() = String::new();
        return PamOutcome::Unavailable;
    }
    let auth = unsafe { pam_authenticate(handle, 0) };
    if dbg { eprintln!("[markhor-lock] pam service {} auth rc={}", service_name, auth); }
    let acct = if auth == 0 {
        unsafe { pam_acct_mgmt(handle, 0) }
    } else {
        -1
    };
    unsafe { pam_end(handle, auth) };
    *PASSWORD.lock().unwrap() = String::new();
    pam_classify(auth, acct)
}

fn pam_classify(auth: c_int, acct: c_int) -> PamOutcome {
    if auth == 0 && acct == 0 {
        PamOutcome::Ok
    } else if matches!(auth, 3 | 4 | 12) {
        // PAM_SERVICE_ERR / PAM_SYSTEM_ERR / PAM_MODULE_UNKNOWN:
        // the service itself is broken, not the password.
        PamOutcome::Unavailable
    } else {
        // Includes PAM_AUTH_ERR (7, wrong password / faillock)
        // and account refusal: never fall back.
        PamOutcome::Refused
    }
}

fn verify_unix_chkpwd(password: &str) -> bool {
    if std::env::var("MARKHOR_LOCK_DEBUG").is_ok() { eprintln!("[markhor-lock] unix_chkpwd start"); }
    use std::io::Write;
    let mut child = match std::process::Command::new("/sbin/unix_chkpwd")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return false,
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(password.as_bytes());
        let _ = stdin.write_all(b"\0");
    }
    // Time-boxed wait: a wedged helper must never hang the lock screen.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(child.wait().map(|s| s.success()).unwrap_or(false));
    });
    let r = rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap_or(false);
    if std::env::var("MARKHOR_LOCK_DEBUG").is_ok() { eprintln!("[markhor-lock] unix_chkpwd done {}", r); }
    r
}

fn verify(user: &str, password: &str) -> bool {
    if password.is_empty() {
        return false;
    }
    match verify_pam(user, password) {
        PamOutcome::Ok => true,
        PamOutcome::Refused => false,
        PamOutcome::Unavailable => verify_unix_chkpwd(password),
    }
}

// --- UI ----------------------------------------------------------------------

struct Lock {
    conn: Conn,
    screen: usize,
    win: Window,
    w: i32,
    h: i32,
    theme: LiveTheme,
    user: String,
    /// Human name shown on screen (GECOS / raised username);
    /// `user` alone is what PAM sees.
    display: String,
    entry: String,
    message: String,
    /// Blurred wallpaper backdrop (v0.0.7), built once per
    /// wallpaper name.
    bg: Option<cairo::ImageSurface>,
    bg_for: Option<String>,
    /// Retained scene (v0.0.42): backdrop / date / clock /
    /// avatar / username / password pill / message nodes.
    /// Typing repaints the pill only (plus the message node
    /// when it clears); the per-second tick repaints the
    /// clock node only when the minute changes and is 0/0
    /// otherwise. Named delta: text grayscale AA on the
    /// transparent retained rasters.
    scene: markhor_render::scene::Scene,
    cfg: markhor_core::login::LoginCfg,
    power_rects: Vec<(i32, i32, i32, i32)>,
    keyboard_label: String,
    session_label: String,
    layout_key: String,
    /// v0.1.4 stage 2: content entrance (backdrop is opaque
    /// from frame 1 — security never waits on motion),
    /// wrong-password shake, unlock fade override.
    entrance: Option<markhor_appkit::Entrance>,
    shake: Option<markhor_appkit::Entrance>,
    alpha_override: Option<f64>,
    /// S10-004: live Caps Lock state (query_pointer mask).
    caps: bool,
    /// R8: server keymap (layout/Caps/numpad/dead keys).
    /// The old hardcoded US-evdev table typed the wrong
    /// password on AZERTY/QWERTZ/Urdu layouts, ignored
    /// Caps Lock case, dropped numpad digits, and inserted
    /// letters for Ctrl/Alt combos.
    keymap: Option<markhor_appkit::Keymap>,
    /// R8: power buttons need a confirming second click
    /// (one stray click shut the machine down from the
    /// lock screen, unsaved work and all).
    /// (button, armed-at); R26: expires after 10 s — an
    /// armed Shut Down used to stay armed indefinitely.
    confirm_power: Option<(usize, std::time::Instant)>,
    power_rx: std::sync::mpsc::Receiver<String>,
    power_tx: std::sync::mpsc::Sender<String>,
    grabbed: bool,
}

/// Real keyboard layout from setxkbmap (v0.0.249 chip),
/// read once at start; "Keyboard" alone when XKB is mute.
fn keyboard_label() -> String {
    let out = std::process::Command::new("setxkbmap").arg("-query").output();
    if let Ok(o) = out {
        for line in String::from_utf8_lossy(&o.stdout).lines() {
            if let Some(v) = line.strip_prefix("layout:") {
                let code = v.trim().split(',').next().unwrap_or("").trim();
                if !code.is_empty() {
                    return code.to_uppercase();
                }
            }
        }
    }
    "Keyboard".into()
}

/// Resample a surface to (nw, nh) with a smoothing filter.
fn resample(src: &cairo::ImageSurface, nw: i32, nh: i32) -> cairo::ImageSurface {
    // Flush pending painting before sampling the source
    // (an unflushed wallpaper surface sampled as flat).
    let mut src_flush = src.clone();
    let _ = &mut src_flush;
    src_flush.flush();
    let (nw, nh) = (nw.max(1), nh.max(1));
    let out = markhor_render::new_surface(nw, nh);
    if let Ok(ctx) = cairo::Context::new(&out) {
        ctx.scale(
            nw as f64 / src.width().max(1) as f64,
            nh as f64 / src.height().max(1) as f64,
        );
        let pat = cairo::SurfacePattern::create(src);
        pat.set_filter(cairo::Filter::Good);
        // Pad, not the default None: edge pixels blended
        // toward transparent black (a hard dark border).
        pat.set_extend(cairo::Extend::Pad);
        let _ = ctx.set_source(&pat);
        let _ = ctx.paint();
    }
    out
}

/// Gaussian lock backdrop (owner: pixelated, not blurred).
/// Root cause: the shared `blur_surface` is ONE 16x downscale
/// (default filter, aliases) + ONE bilinear upscale, so the
/// 80x50 source grid showed as blocks/staircase ridges at
/// full screen. This is the proper cheap gaussian: halve
/// repeatedly down to 1/divisor (area-filter approximation,
/// no aliasing), a real 3-box gaussian pass there, double
/// back up in steps, another gaussian at quarter resolution,
/// then the final smooth upscale. The result is an opaque
/// surface painted as-is, so compositor-off looks identical.
/// Built once and cached by `bg_for` (spec+size+divisor).
fn lock_blur(src: &cairo::ImageSurface, w: i32, h: i32, divisor: i32) -> cairo::ImageSurface {
    let divisor = divisor.clamp(2, 32);
    let (tw, th) = ((w / divisor).max(1), (h / divisor).max(1));
    // Down: iterative halving, never a single big jump.
    let mut cur = src.clone();
    while cur.width() > tw * 2 || cur.height() > th * 2 {
        let nw = (cur.width() / 2).max(tw);
        let nh = (cur.height() / 2).max(th);
        cur = resample(&cur, nw, nh);
    }
    if cur.width() != tw || cur.height() != th {
        cur = resample(&cur, tw, th);
    }
    // Real gaussian at small scale: sigma ~1.5 small px
    // (~divisor*1.5 full px) melts the sampling grid.
    cur = markhor_render::blur_surface_gauss(&cur, 3);
    // Up: doublings to quarter resolution, gaussian there
    // (radius ~divisor/4 quarter px; half-res cost 4x for
    // no visible gain), then doublings to full size.
    let (hw, hh) = ((w / 4).max(1), (h / 4).max(1));
    while cur.width() < hw || cur.height() < hh {
        let nw = (cur.width() * 2).min(hw).max(1);
        let nh = (cur.height() * 2).min(hh).max(1);
        cur = resample(&cur, nw, nh);
    }
    cur = markhor_render::blur_surface_gauss(&cur, (divisor / 4).max(2));
    while cur.width() < w || cur.height() < h {
        let nw = (cur.width() * 2).min(w).max(1);
        let nh = (cur.height() * 2).min(h).max(1);
        cur = resample(&cur, nw, nh);
    }
    cur
}

/// Blockiness metric: mean |horizontal gradient| on the
/// old 1/divisor sampling grid vs off it, sampled rows.
/// Pixelated = gradients concentrated on grid lines
/// (ratio >> 1); a gaussian spread gives ratio ~1.
/// Returns (grid_mean, off_mean).
fn blur_grid_gradients(s: &mut cairo::ImageSurface, divisor: i32) -> (f64, f64) {
    // &mut, no clone: cairo data() refuses a surface with
    // other references, which read as a flat image.
    s.flush();
    let (w, h, stride) = (s.width().max(1) as usize, s.height().max(1) as usize, s.stride().max(0) as usize);
    let Ok(data) = s.data() else { return (0.0, 0.0) };
    let div = divisor.clamp(2, 32) as usize;
    let (mut g, mut gn, mut o, mut on) = (0f64, 0u64, 0f64, 0u64);
    let mut row = 0usize;
    while row < h {
        for x in 1..w {
            let i = row * stride + x * 4;
            if i + 4 > data.len() { break; }
            let d: f64 = (0..3)
                .map(|c| (data[i + c] as f64 - data[i - 4 + c] as f64).abs())
                .sum::<f64>() / 3.0;
            if x % div == 0 { g += d; gn += 1; } else { o += d; on += 1; }
        }
        row += 7; // sample stride, not layout geometry
    }
    (
        if gn > 0 { g / gn as f64 } else { 0.0 },
        if on > 0 { o / on as f64 } else { 0.0 },
    )
}

impl Lock {
    /// v0.0.229: the effective wallpaper spec for the
    /// current Place (wallpapers.toml v2) — the lock
    /// screen used to ignore per-Place/Photos wallpapers
    /// and always show theme.wallpaper.
    fn current_spec(&self) -> markhor_theme::wallpaper::Spec {
        let space = markhor_x11::current_desktop(&self.conn, 0);
        markhor_theme::wallpaper::Store::load().effective(space, &self.theme.theme)
    }

    /// macOS login backdrop: the current wallpaper spec
    /// laid out by the shared geometry (Fill/Fit/Stretch/
    /// Center/Tile/solid/gradient), frost-blurred. Built
    /// from the wallpaper FILE (never a snapshot of the
    /// desktop — the lock screen must not leak window
    /// content). Fit bars blur too, matching macOS.
    fn build_bg(&mut self, spec: &markhor_theme::wallpaper::Spec, blur: bool) {
        let scaled = cairo::ImageSurface::create(cairo::Format::ARgb32, self.w, self.h)
            .expect("lock bg");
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
        self.bg = Some(if blur {
            let started = std::time::Instant::now();
            let mut blurred = lock_blur(
                &scaled,
                self.w,
                self.h,
                self.theme.metrics.blur_divisor,
            );
            let (grid, off) =
                blur_grid_gradients(&mut blurred, self.theme.metrics.blur_divisor);
            println!(
                "LOCK_BG_BLUR ms={} {}x{} divisor={} grid_grad={:.2} off_grad={:.2} ratio={:.2}",
                started.elapsed().as_millis(),
                self.w,
                self.h,
                self.theme.metrics.blur_divisor,
                grid,
                off,
                if off > 0.001 { grid / off } else { 1.0 },
            );
            blurred
        } else {
            scaled
        });
    }

    fn draw(&mut self) {
        use markhor_core::login::login_layout_font;
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        // v0.0.248: everything below is the user's login.toml
        // (Settings -> Login Screen). Reloaded on every draw, so
        // the per-second tick picks up edits live; the scene
        // versions hash the config, so an unchanged config still
        // repaints nothing.
        // Stay above the floating Dock (v0.0.247 limit:
        // it drew over the lock screen in Xvfb proofs).
        let _ = self.conn.configure_window(self.win,
            &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
        self.cfg = markhor_core::login::LoginCfg::load();
        let c = self.cfg.clone();
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let gen = self.theme.generation;
        let (w, h) = (self.w, self.h);
        let mut spec = self.current_spec();
        if !c.wallpaper_image.is_empty() {
            spec.source = markhor_theme::wallpaper::Source::Image {
                file: c.wallpaper_image.clone(),
            };
            spec.change_with_appearance = false;
            spec.dark_file = None;
        }
        // Cache key carries size + divisor too: a resize or
        // a blur-token edit must rebuild, never stretch the
        // stale cached backdrop.
        let bg_key = format!(
            "{}|{}|blur={}|bg={}|{}x{}|div={}",
            spec.key(),
            t.colors.wallpaper_fallback,
            c.wallpaper_blur,
            c.background,
            w,
            h,
            m.blur_divisor
        );
        if self.bg_for.as_deref() != Some(bg_key.as_str()) {
            if c.background == "wallpaper" {
                self.build_bg(&spec, c.wallpaper_blur);
            } else {
                self.bg = None;
            }
            self.bg_for = Some(bg_key);
        }
        let mut l = login_layout_font(w, h, &c, m.font_size);
        // One machine-readable layout line per config, so
        // proofs assert measured gaps against the tokens.
        let lkey = format!("{:?}|{}x{}|{}", c, w, h, m.font_size);
        if self.layout_key != lkey {
            self.layout_key = lkey;
            println!("LOCK_LAYOUT box={},{},{},{} avatar_y={} greeting_y={} user_y={} pill={},{},{} clock_bottom={} clock_format={} message_y={} logo={},{} power_y={} pad={} avatar_gap={} text_gap={} field_gap={} block_gap={} content_x={} align={}",
                l.box_x, l.box_y, l.box_w, l.box_h, l.avatar_y, l.greeting_y,
                l.user_y, l.pill_y, l.pill_w as i32, l.pill_h, l.clock_bottom,
                c.clock_format,
                l.message_y, l.logo_x, l.logo_y, l.power_y, l.spacing.pad_y,
                l.spacing.avatar_gap, l.spacing.text_gap, l.spacing.field_gap,
                l.spacing.block_gap, l.content_x, c.alignment);
        }
        // R26: in-process (was two `date` forks per 1 s tick
        // and per keystroke repaint, forever while locked).
        let parts = markhor_core::local_time_parts();
        let date_line = if c.show_date {
            parts.map(|p| c.format_date(p.wday, p.y, p.m, p.d))
                .unwrap_or_default()
        } else {
            String::new()
        };
        let clock = parts.map(|p| c.format_clock(p.h, p.mi, p.s))
            .unwrap_or_default();
        let date_size = l.ty.date;
        let clock_size = l.ty.clock;
        let clock_family = c.clock_family(&m.font_family).to_string();
        let clock_weight = markhor_render::login_weight(&c.clock_weight);
        let initial: String = self.display.chars().next().unwrap_or('?').to_uppercase().collect();
        let dots = markhor_appkit::password_mask(&self.entry);
        let shown = if dots.is_empty() { if self.caps { "Password".into() } else { "Enter Password".to_string() } } else { dots };
        let scratch = markhor_render::new_surface(4, 4);
        let sctx = cairo::Context::new(&scratch).unwrap();
        let (date_tw, date_th) = markhor_render::text_size(&sctx, &m.font_family, date_size, markhor_render::Weight::Semibold, &date_line);
        let (clock_tw, clock_th) = markhor_render::text_size(&sctx, &clock_family, clock_size, clock_weight, &clock);
        let (user_tw, user_th) = markhor_render::text_size(&sctx, &m.font_family, l.ty.user, markhor_render::Weight::Semibold, &self.display);
        let (greet_tw, greet_th) = markhor_render::text_size(&sctx, &m.font_family, l.ty.greeting, markhor_render::Weight::Normal, &c.greeting);
        let (msg_tw, msg_th) = markhor_render::text_size(&sctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, &self.message);
        drop(sctx);
        // A long clock (seconds + AM, serif) centred on a
        // left/right box clipped the screen edge in the
        // first v0.0.249 proof; clamp by measured width.
        let half = clock_tw.max(date_tw) / 2.0 + 16.0;
        if c.alignment != "left" && half * 2.0 < w as f64 {
            l.clock_cx = l.clock_cx.clamp(half, w as f64 - half);
        }
        let pad = 6i32;
        let hug = |cx: f64, tw: f64, th: f64, top: f64| -> Bounds {
            Bounds::new(
                (cx - tw / 2.0).floor() as i32 - pad,
                top.floor() as i32 - pad,
                tw.ceil() as i32 + 2 * pad,
                th.ceil() as i32 + 2 * pad,
            )
        };
        let hidden = Bounds::new(0, 0, 1, 1);
        // 0.1.2: one column edge. Left-aligned, every element
        // (date, clock, picture, name, field, message) starts
        // at content_x; centred, each hugs its centre as before.
        let left_al = c.alignment == "left";
        let col_x = l.content_x as f64;
        let place = |cx: f64, tw: f64, th: f64, top: f64| -> Bounds {
            if left_al {
                let x = col_x.min((w as f64 - tw - 16.0).max(8.0));
                Bounds::new(x.floor() as i32 - pad, top.floor() as i32 - pad,
                    tw.ceil() as i32 + 2 * pad, th.ceil() as i32 + 2 * pad)
            } else { hug(cx, tw, th, top) }
        };
        let avatar_x = if left_al { col_x }
            else { l.cx - c.avatar_size as f64 / 2.0 };
        let field_x = if left_al { col_x } else { l.cx - l.pill_w / 2.0 };
        let clock_on = c.clock_position != "hidden";
        let cfg_key = format!("{:?}", c);
        let ver = |tag: &str, extra: &dyn Fn(&mut VersionBuilder)| -> u64 {
            let mut v = VersionBuilder::new();
            v.str(tag).u64(gen).str(&t.mode).str(&cfg_key);
            extra(&mut v);
            v.finish()
        };
        // Power buttons (bottom right): real logind actions,
        // hit-tested in the event loop from these same rects.
        let power_labels = ["Sleep", "Restart", "Shut Down"];
        let confirm_power = self.confirm_power.map(|(i, _)| i);
        let pw_w = l.power_w;
        self.power_rects = if c.show_power {
            (0..3)
                .map(|i| (w - 28 - (3 - i) * (pw_w + 10) + 10, l.power_y, pw_w, l.power_h))
                .collect()
        } else {
            Vec::new()
        };
        let power_rects = self.power_rects.clone();
        let mut specs = vec![
            NodeSpec::new(1, Bounds::new(0, 0, w, h), ver("lock-backdrop", &|v: &mut VersionBuilder| {
                v.str(self.bg_for.as_deref().unwrap_or("")).bool(self.bg.is_some());
            })),
            NodeSpec::new(9, if c.style == "none" { hidden }
                else if c.style == "minimal" { Bounds::new(0, 0, w, h) }
                else { Bounds::new(l.box_x - pad, l.box_y - pad, l.box_w + 2 * pad, l.box_h + 2 * pad) },
                ver("lock-box", &|_v: &mut VersionBuilder| {})),
            NodeSpec::new(2, if clock_on && c.show_date { place(l.clock_cx, date_tw, date_th, l.date_y) } else { hidden },
                ver("lock-date", &|v: &mut VersionBuilder| { v.str(&date_line); })),
            NodeSpec::new(3, if clock_on { place(l.clock_cx, clock_tw, clock_th, l.clock_y) } else { hidden },
                ver("lock-clock", &|v: &mut VersionBuilder| { v.str(&clock); })),
            NodeSpec::new(4, if c.show_avatar { Bounds::new(avatar_x as i32 - pad, l.avatar_y - pad, c.avatar_size + 2 * pad, c.avatar_size + 2 * pad) } else { hidden },
                ver("lock-avatar", &|v: &mut VersionBuilder| { v.str(&initial); })),
            NodeSpec::new(10, if c.greeting.is_empty() { hidden } else { place(l.cx, greet_tw, greet_th, l.greeting_y as f64) },
                ver("lock-greeting", &|_v: &mut VersionBuilder| {})),
            NodeSpec::new(5, if c.show_username { place(l.cx, user_tw, user_th, l.user_y as f64) } else { hidden },
                ver("lock-user", &|v: &mut VersionBuilder| { v.str(&self.display); })),
            NodeSpec::new(6, Bounds::new(field_x as i32 - pad, l.pill_y - pad, l.pill_w as i32 + 2 * pad, l.pill_h + 2 * pad),
                ver("lock-pill", &|v: &mut VersionBuilder| { v.str(&shown).bool(self.entry.is_empty()).bool(self.caps); })),
            NodeSpec::new(7, place(l.cx, msg_tw.max(1.0), msg_th.max(1.0), l.message_y as f64),
                ver("lock-message", &|v: &mut VersionBuilder| { v.str(&self.message); })),
            NodeSpec::new(8, if c.show_logo { Bounds::new(l.logo_x, l.logo_y, c.logo_size, c.logo_size) } else { hidden },
                ver("lock-logo", &|_v: &mut VersionBuilder| {})),
            NodeSpec::new(11, if c.show_power { Bounds::new(w - 28 - 3 * (pw_w + 10), l.power_y - pad, 3 * (pw_w + 10), l.power_h + 2 * pad) } else { hidden },
                ver("lock-power", &|v: &mut VersionBuilder| {
                    v.u64(confirm_power.map(|i| i as u64 + 1).unwrap_or(0));
                })),
            // R28: chips node clamped so it cannot run
            // under the power buttons on narrow screens.
            NodeSpec::new(12, if c.show_keyboard || c.show_session { Bounds::new(l.chips_x - pad, l.chips_y - pad, (w - 28 - 3 * (pw_w + 10) - l.chips_x - 10).clamp(120, 340), l.power_h + 2 * pad) } else { hidden },
                ver("lock-chips", &|v: &mut VersionBuilder| { v.str(&self.keyboard_label).str(&self.session_label); })),
        ];
        // v0.1.4 stage 2 motion over the retained nodes:
        // content fades/rises in (node 1 backdrop excluded),
        // the pill shakes on a wrong password, unlock fades
        // content out. Recomposite only, no repaint.
        {
            let (alpha, dy) = if let Some(a) = self.alpha_override {
                (a, 0)
            } else {
                match &self.entrance {
                    Some(e) if m.fade_on() => {
                        e.note_frame();
                        (e.alpha(), e.offset(&m).round() as i32)
                    }
                    _ => (1.0, 0),
                }
            };
            if self.entrance.as_ref().map(|e| !e.active()).unwrap_or(false) {
                self.entrance = None;
            }
            let shake_x = match &self.shake {
                Some(e) if m.animations_on() => {
                    e.note_frame();
                    let t = e.raw();
                    ((t * std::f64::consts::TAU * 3.0).sin()
                        * (1.0 - t) * m.popover_entrance_offset as f64
                        * m.effective_intensity()).round() as i32
                }
                _ => 0,
            };
            if self.shake.as_ref().map(|e| !e.active()).unwrap_or(false) {
                self.shake = None;
            }
            for sp in specs.iter_mut() {
                if sp.id != 1 {
                    sp.opacity = alpha;
                    sp.bounds.y += dy;
                }
                if sp.id == 6 { sp.bounds.x += shake_x; }
            }
        }
        let user = self.display.clone();
        let message = self.message.clone();
        let entry_empty = self.entry.is_empty();
        let caps = self.caps;
        let bg = &self.bg;
        let accent = c
            .accent_hex()
            .map(|hex| t.colors.c(hex))
            .unwrap_or_else(|| t.colors.c(&t.colors.accent));
        // Card text follows the theme; over a dark ground
        // it is white; a light solid ground keeps theme ink
        // (white on light was the obvious trap).
        let dark_ground = c.background != "solid" || t.mode == "dark";
        let ground_ink = if dark_ground { Rgba(1.0, 1.0, 1.0, 0.97) }
            else { t.colors.c(&t.colors.text) };
        let ink = if c.style == "card" {
            t.colors.c(&t.colors.text)
        } else {
            ground_ink
        };
        let chips: Vec<String> = [
            c.show_keyboard.then(|| self.keyboard_label.clone()),
            c.show_session.then(|| self.session_label.clone()),
        ].into_iter().flatten().collect();
        let mut scene = std::mem::take(&mut self.scene);
        scene.frame(&self.conn, self.win, w, h, &specs, &mut |id, ctx, nw, nh| {
            let mut fo = cairo::FontOptions::new().unwrap();
            fo.set_antialias(cairo::Antialias::Gray);
            ctx.set_font_options(&fo);
            match id {
                1 => {
                    if let Some(bg) = bg {
                        let _ = ctx.set_source_surface(bg, 0.0, 0.0);
                        let _ = ctx.paint();
                    } else if c.background == "wallpaper" {
                        let top = t.colors.c(&t.colors.background);
                        let bottom = t.colors.c(&t.colors.accent).with_alpha(0.55);
                        markhor_render::vertical_gradient(ctx, 0.0, 0.0, w as f64, h as f64, top, bottom);
                    } else {
                        markhor_render::paint_login_ground(ctx, w as f64, h as f64,
                            &c.background, accent, t.colors.c(&t.colors.background));
                    }
                    if c.wallpaper_dim > 0.0 {
                        markhor_render::set(ctx, Rgba(0.0, 0.0, 0.0, c.wallpaper_dim));
                        ctx.rectangle(0.0, 0.0, w as f64, h as f64);
                        let _ = ctx.fill();
                    }
                }
                9 => {
                    if c.style == "card" {
                        markhor_appkit::draw_login_card(ctx, pad as f64,
                            pad as f64, l.box_w as f64, l.box_h as f64,
                            c.box_radius,
                            t.colors.c(&t.colors.surface).with_alpha(c.box_opacity),
                            &t);
                    } else if c.style == "minimal" {
                        // Full-screen node: a scrim, no slab.
                        markhor_render::paint_login_scrim(ctx, w as f64,
                            h as f64, &c.position, dark_ground,
                            c.box_opacity);
                    }
                }
                2 => {
                    markhor_render::draw_text(ctx, pad as f64, pad as f64, &m.font_family, date_size, markhor_render::Weight::Semibold, ground_ink.with_alpha(0.85), &date_line);
                }
                3 => {
                    markhor_render::draw_text(ctx, pad as f64, pad as f64, &clock_family, clock_size, clock_weight, ground_ink, &clock);
                }
                4 => {
                    let size = c.avatar_size as f64;
                    let (ax, ay) = (pad as f64, pad as f64);
                    let radius = if c.avatar_shape == "squircle" { size * 0.28 } else { size / 2.0 };
                    let picture = if !c.avatar_image.is_empty() {
                        Some(std::path::PathBuf::from(&c.avatar_image))
                    } else {
                        let face = markhor_core::home_dir().join(".face");
                        face.exists().then_some(face)
                    };
                    let surf = picture.and_then(|p| markhor_render::load_image_surface(&p));
                    if let Some(surf) = surf {
                        let _ = ctx.save();
                        markhor_render::rounded_rect(ctx, ax, ay, size, size, radius);
                        ctx.clip();
                        let (iw, ih) = (surf.width() as f64, surf.height() as f64);
                        let s = (size / iw.max(1.0)).max(size / ih.max(1.0));
                        ctx.translate(ax + (size - iw * s) / 2.0, ay + (size - ih * s) / 2.0);
                        ctx.scale(s, s);
                        let _ = ctx.set_source_surface(&surf, 0.0, 0.0);
                        let _ = ctx.paint();
                        let _ = ctx.restore();
                    } else {
                        markhor_render::paint_login_initial(ctx, ax, ay,
                            size, radius, &initial, &m.font_family, ink,
                            c.style == "card");
                    }
                    if c.avatar_ring != "none" {
                        let ring = if c.avatar_ring == "white" {
                            Rgba(1.0, 1.0, 1.0, 0.95) } else { accent };
                        markhor_render::stroke_rounded(ctx, ax - 2.0, ay - 2.0,
                            size + 4.0, size + 4.0, radius + 2.0, ring, 1.5);
                    }
                    let _ = (nw, nh);
                }
                10 => {
                    markhor_render::draw_text(ctx, pad as f64, pad as f64, &m.font_family, l.ty.greeting, markhor_render::Weight::Normal, ink.with_alpha(0.78), &c.greeting);
                }
                5 => {
                    markhor_render::draw_text(ctx, pad as f64, pad as f64, &m.font_family, l.ty.user, markhor_render::Weight::Semibold, ink, &user);
                }
                6 => {
                    markhor_render::paint_login_field(ctx, pad as f64, pad as f64,
                        l.pill_w, l.pill_h as f64, &c.input_style, accent,
                        c.style == "card", ink);
                    // Underline has no white fill: ink follows
                    // the ground/card, filled styles keep dark ink.
                    let col = if c.input_style == "underline" || c.input_style == "glass" {
                        ink.with_alpha(if entry_empty { 0.72 } else { 1.0 })
                    } else if entry_empty {
                        Rgba(0.42, 0.42, 0.46, 1.0)
                    } else {
                        Rgba(0.08, 0.08, 0.10, 1.0)
                    };
                    // Left column: text starts inside the field,
                    // like every other left edge on the screen.
                    let inset = if left_al { 20.0 } else { 0.0 };
                    markhor_render::draw_text_box_vcenter(ctx,
                        pad as f64 + inset, pad as f64,
                        l.pill_w - 2.0 * inset, l.pill_h as f64,
                        &m.font_family, l.ty.input,
                        markhor_render::Weight::Normal, col, &shown, !left_al);
                    if caps {
                        // S10-004 Caps Lock badge inside the field.
                        let label = "\u{21ea} Caps Lock";
                        let (tw, _) = markhor_render::text_size(ctx,
                            &m.font_family, m.small_font_size,
                            markhor_render::Weight::Semibold, label);
                        let bw = tw + 16.0;
                        let bx = pad as f64 + l.pill_w - bw - 6.0;
                        let bh = (l.pill_h as f64 - 10.0).max(16.0);
                        let by = pad as f64 + (l.pill_h as f64 - bh) / 2.0;
                        // 2026-12-21: filled pair — white on a
                        // deepened orange, not black on raw.
                        let (fill, badge_ink) =
                            markhor_theme::filled_pair("#ff9500");
                        markhor_render::fill_rounded(ctx, bx, by, bw, bh,
                            bh / 2.0, fill);
                        markhor_render::draw_text_box_vcenter(ctx, bx, by,
                            bw, bh, &m.font_family, m.small_font_size,
                            markhor_render::Weight::Semibold,
                            badge_ink, label, true);
                    }
                }
                8 => {
                    markhor_render::paint_login_logo(ctx, 0.0, 0.0,
                        c.logo_size as f64, &c.logo_variant, dark_ground, accent);
                }
                11 => {
                    for (i, (rx, _ry, rw, rh)) in power_rects.iter().enumerate() {
                        let x = (rx - (w - 28 - 3 * (pw_w + 10))) as f64;
                        markhor_render::fill_rounded(ctx, x, pad as f64, *rw as f64, *rh as f64, 18.0,
                            Rgba(0.0, 0.0, 0.0, 0.22));
                        markhor_render::stroke_rounded(ctx, x, pad as f64, *rw as f64, *rh as f64, 18.0,
                            Rgba(1.0, 1.0, 1.0, 0.24), 1.0);
                        markhor_render::draw_text_box_vcenter(ctx, x, pad as f64, *rw as f64, *rh as f64,
                            &m.font_family, m.font_size, markhor_render::Weight::Semibold,
                            Rgba(1.0, 1.0, 1.0, 0.96),
                            if confirm_power == Some(i) { "Confirm?" } else { power_labels[i] }, true);
                    }
                }
                12 => {
                    let mut cx2 = pad as f64;
                    for text in &chips {
                        cx2 += markhor_render::paint_login_chip(ctx, cx2,
                            pad as f64, l.power_h as f64, &m.font_family,
                            l.ty.small, text) + 10.0;
                    }
                }
                _ => {
                    if !message.is_empty() {
                        markhor_render::draw_text(ctx, pad as f64, pad as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, ground_ink, &message);
                    }
                }
            }
        });
        self.scene = scene;
    }
}

/// Current Caps Lock state from the server pointer mask
/// (event state lags the Caps_Lock key itself).
fn caps_lock_on(conn: &Conn, win: Window) -> bool {
    conn.query_pointer(win).ok().and_then(|c| c.reply().ok())
        .map(|r| u16::from(r.mask) & 2 != 0)
        .unwrap_or(false)
}

fn main() {
    let user = std::env::var("USER").unwrap_or_else(|_| "user".into());
    let (conn, screen) = match markhor_x11::connect() {
        Ok(v) => v,
        Err(e) => {
            markhor_core::log("markhor-lock", &format!("connect failed: {}", e));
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
        EventMask::KEY_PRESS | EventMask::EXPOSURE | EventMask::BUTTON_PRESS,
        true,
    )
    .expect("lock window");
    markhor_x11::set_str_property(&conn, win, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), "markhor-lock");
    // v0.0.249 (owner bug: floating Dock above the lock
    // screen). Root cause: the lock carried no
    // _NET_WM_STATE_ABOVE, and the Dock's 400 ms restack
    // slots itself above the topmost NON-ABOVE window —
    // i.e. above the lock, every time. The lock is now
    // ABOVE (the Dock restack skips ABOVE windows and the
    // WM re-raises them), and _MARKHOR_LOCK tells the Dock
    // to unmap outright while a lock window is viewable.
    if let Ok(atoms) = markhor_x11::Atoms::load(&conn) {
        let _ = conn.change_property32(PropMode::REPLACE, win,
            atoms.net_wm_state, AtomEnum::ATOM, &[atoms.net_wm_state_above]);
        markhor_x11::set_cardinal(&conn, win, atoms.markhor_lock, &[1]);
    }
    let _ = conn.map_window(win);
    let _ = conn.configure_window(win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
    let _ = conn.set_input_focus(InputFocus::PARENT, win, Time::CURRENT_TIME);
    // Grabs: retry briefly (another client may hold a transient grab).
    // R8: success is tracked — a failed grab used to be
    // silently accepted, leaving keys going to whoever
    // held the grab; the loop now keeps retrying.
    let mut grabbed = false;
    for _ in 0..20 {
        let kg = conn.grab_keyboard(false, win, Time::CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC);
        if let Ok(cookie) = kg {
            if let Ok(reply) = cookie.reply() {
                if reply.status == GrabStatus::SUCCESS {
                    grabbed = true;
                    break;
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    if !grabbed {
        println!("LOCK_GRAB_PENDING");
        markhor_core::log("markhor-lock", "keyboard grab pending, retrying");
    }
    let _ = conn.grab_pointer(false, win, EventMask::BUTTON_PRESS, GrabMode::ASYNC, GrabMode::ASYNC, win, 0u32, Time::CURRENT_TIME);
    conn.flush().unwrap();

    let (power_tx, power_rx) = std::sync::mpsc::channel::<String>();
    let mut lock = Lock {
        conn, screen,
        win,
        w: sw as i32,
        h: sh as i32,
        theme,
        display: markhor_core::login::display_name(&user),
        user,
        entry: String::new(),
        message: String::new(),
        bg: None,
        bg_for: None,
        scene: markhor_render::scene::Scene::new(),
        cfg: markhor_core::login::LoginCfg::load(),
        power_rects: Vec::new(),
        keyboard_label: keyboard_label(),
        session_label: std::env::var("XDG_SESSION_DESKTOP")
            .ok().filter(|v| !v.is_empty())
            .map(|v| if v.eq_ignore_ascii_case("markhor") { "Markhor".into() } else { v })
            .unwrap_or_else(|| "Markhor".into()),
        layout_key: String::new(),
        entrance: None, shake: None, alpha_override: None, caps: false,
        keymap: None, confirm_power: None,
        power_rx, power_tx,
        grabbed,
    };
    lock.keymap = markhor_appkit::Keymap::load(&lock.conn);
    lock.entrance = Some(markhor_appkit::Entrance::named(
        lock.theme.metrics.motion_ms(markhor_theme::MotionKind::MissionDeck), "lock"));
    lock.draw();
    println!("LOCK_READY user={}", lock.user);
    markhor_core::log("markhor-lock", "LOCK_READY");

    let mut last_tick = std::time::Instant::now();
    loop {
        // Per-second tick (v0.0.42): the retained scene makes
        // an unchanged minute 0 painted / 0 presented; a
        // minute change repaints the clock node only. Before
        // this the lock clock never advanced while locked.
        if last_tick.elapsed() >= std::time::Duration::from_secs(1) {
            last_tick = std::time::Instant::now();
            lock.theme.poll();
            if lock.confirm_power
                .map(|(_, at)| at.elapsed() > std::time::Duration::from_secs(10))
                .unwrap_or(false) {
                lock.confirm_power = None;
                lock.message.clear();
                println!("LOCK_POWER_CONFIRM_EXPIRED");
            }
            lock.caps = caps_lock_on(&lock.conn, lock.win);
            // R8: keep retrying a failed keyboard grab.
            if !lock.grabbed {
                if let Ok(cookie) = lock.conn.grab_keyboard(false, lock.win,
                    Time::CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC) {
                    if let Ok(reply) = cookie.reply() {
                        if reply.status == GrabStatus::SUCCESS {
                            lock.grabbed = true;
                            println!("LOCK_GRABBED");
                        }
                    }
                }
            }
            // R8: a resolution/monitor change while locked
            // left the desktop exposed beyond the window.
            let (nsw, nsh) = markhor_x11::screen_size(&lock.conn, lock.screen);
            if nsw as i32 != lock.w || nsh as i32 != lock.h {
                lock.w = nsw as i32;
                lock.h = nsh as i32;
                lock.bg_for = None;
                let _ = lock.conn.configure_window(lock.win,
                    &ConfigureWindowAux::new().width(nsw as u32).height(nsh as u32));
                lock.scene.invalidate_present();
                println!("LOCK_RESIZED {}x{}", lock.w, lock.h);
            }
            // R8: async power-action result (systemctl can
            // fail after spawn; the old message claimed
            // success forever).
            while let Ok(msg) = lock.power_rx.try_recv() {
                lock.message = msg;
            }
            lock.keymap = markhor_appkit::Keymap::load(&lock.conn);
            lock.draw();
            let _ = lock.conn.flush();
        }
        let animating = lock.entrance.as_ref().map(|e| e.active()).unwrap_or(false)
            || lock.shake.as_ref().map(|e| e.active()).unwrap_or(false);
        if animating {
            let iv = lock.theme.metrics.frame_interval_ms(false);
            if lock.entrance.as_ref().map(|e| e.due(iv)).unwrap_or(false)
                || lock.shake.as_ref().map(|e| e.due(iv)).unwrap_or(false) {
                lock.draw();
                let _ = lock.conn.flush();
            }
        }
        let event = match lock.conn.poll_for_event() {
            Ok(Some(e)) => e,
            Ok(None) => {
                std::thread::sleep(std::time::Duration::from_millis(
                    if animating { lock.theme.metrics.frame_interval_ms(false) } else { 30 }));
                continue;
            }
            Err(_) => std::process::exit(1),
        };
        match event {
            Event::Expose(_) => {
                lock.scene.invalidate_present();
                lock.draw();
            }
            Event::KeyPress(e) => {
                let state: u16 = e.state.into();
                let caps_now = caps_lock_on(&lock.conn, lock.win);
                if caps_now != lock.caps {
                    lock.caps = caps_now;
                    println!("LOCK_CAPS on={}", lock.caps);
                    lock.draw();
                }
                // R8: decode through the server keymap
                // (layout/Caps/numpad/dead keys), not a
                // hardcoded US table. Ctrl/Alt combos never
                // insert (Ctrl+C used to type 'c'); Ctrl+U
                // clears, as before.
                let decoded = lock.keymap.as_ref()
                    .and_then(|km| km.decode(e.detail, state))
                    .or_else(|| markhor_appkit::decode_key(e.detail, state));
                if state & 4 != 0 {
                    if matches!(decoded, Some(markhor_appkit::Key::Char('u' | 'U'))) {
                        lock.entry.clear();
                        lock.draw();
                    }
                } else if state & 8 != 0 {
                    // Alt combos: not password input.
                } else {
                match decoded {
                    // Return and keypad Enter both verify.
                    Some(markhor_appkit::Key::Enter) => {
                        // Never log the entry, debug flag or not.
                        // Empty entry: no PAM round (it only
                        // adds a failure delay / count).
                        if lock.entry.is_empty() {
                            lock.message = "Enter your password".into();
                            lock.draw();
                            let _ = lock.conn.flush();
                            continue;
                        }
                        lock.message = "Verifying\u{2026}".into();
                        lock.draw();
                        let _ = lock.conn.flush();
                        let pw = std::mem::take(&mut lock.entry);
                        if verify(&lock.user, &pw) {
                            // Fade content out before the window
                            // goes (Page duration; grabs held
                            // throughout, motion-off skips).
                            let dur = lock.theme.metrics.motion_ms(markhor_theme::MotionKind::Page);
                            if dur > 0 {
                                let e = markhor_appkit::Entrance::named(dur, "unlock");
                                while e.active() {
                                    e.note_frame();
                                    lock.alpha_override = Some(1.0 - e.progress());
                                    lock.draw();
                                    let _ = lock.conn.flush();
                                    std::thread::sleep(std::time::Duration::from_millis(
                                        lock.theme.metrics.frame_interval_ms(false)));
                                }
                            }
                            println!("UNLOCKED");
                            markhor_core::log("markhor-lock", "UNLOCKED");
                            let _ = lock.conn.ungrab_keyboard(Time::CURRENT_TIME);
                            let _ = lock.conn.ungrab_pointer(Time::CURRENT_TIME);
                            let _ = lock.conn.destroy_window(lock.win);
                            let _ = lock.conn.flush();
                            std::process::exit(0);
                        } else {
                            lock.message = "Incorrect password — try again".into();
                            lock.shake = Some(markhor_appkit::Entrance::named(
                                lock.theme.metrics.motion_ms(markhor_theme::MotionKind::Banner),
                                "lock-shake"));
                            lock.draw();
                        }
                    }
                    Some(markhor_appkit::Key::Backspace) => {
                        lock.entry.pop();
                        lock.confirm_power = None;
                        lock.draw();
                    }
                    Some(markhor_appkit::Key::Escape) => {
                        if lock.confirm_power.take().is_some() {
                            lock.message.clear();
                            lock.draw();
                        }
                    }
                    Some(markhor_appkit::Key::Char(ch)) => {
                        if lock.entry.chars().count() < 128 {
                            lock.entry.push(ch);
                        }
                        lock.message.clear();
                        lock.confirm_power = None;
                        lock.draw();
                    }
                    _ => {}
                }
                }
            }
            Event::ButtonPress(e) => {
                // Power buttons (login.toml show_power): real
                // logind actions. Nothing else on the lock
                // screen is clickable, and these never unlock.
                let (mx, my) = (e.event_x as i32, e.event_y as i32);
                let mut hit_power = false;
                for (i, (x, y, w2, h2)) in lock.power_rects.clone().iter().enumerate() {
                    if mx >= *x && mx < x + w2 && my >= *y && my < y + h2 {
                        hit_power = true;
                        // R8: first click arms, second confirms.
                        if lock.confirm_power.map(|(j, _)| j) != Some(i) {
                            lock.confirm_power =
                                Some((i, std::time::Instant::now()));
                            lock.message = format!(
                                "Click {} again to confirm",
                                ["Sleep", "Restart", "Shut Down"][i]);
                            println!("LOCK_POWER_CONFIRM i={}", i);
                            lock.draw();
                            break;
                        }
                        lock.confirm_power = None;
                        let verb = ["suspend", "reboot", "poweroff"][i];
                        markhor_core::log("markhor-lock", &format!("POWER {verb}"));
                        lock.message = match verb {
                            "suspend" => "Suspending\u{2026}".into(),
                            "reboot" => "Restarting\u{2026}".into(),
                            _ => "Shutting down\u{2026}".into(),
                        };
                        // R8: wait for systemctl off-thread and
                        // report a real failure (polkit denial
                        // etc.) instead of claiming success.
                        let tx = lock.power_tx.clone();
                        std::thread::spawn(move || {
                            let r = std::process::Command::new("systemctl")
                                .arg(verb).output();
                            match r {
                                Ok(o) if o.status.success() => {}
                                Ok(o) => {
                                    let err = String::from_utf8_lossy(&o.stderr)
                                        .trim().lines().next().unwrap_or("")
                                        .to_string();
                                    let _ = tx.send(format!(
                                        "Could not {}: {}", verb,
                                        if err.is_empty() { o.status.to_string() } else { err }));
                                }
                                Err(e) => {
                                    let _ = tx.send(format!("Could not {}: {}", verb, e));
                                }
                            }
                        });
                        lock.draw();
                    }
                }
                if !hit_power && lock.confirm_power.is_some() {
                    lock.confirm_power = None;
                    lock.draw();
                }
            }
            _ => {}
        }
        let _ = lock.conn.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic(w: i32, h: i32) -> cairo::ImageSurface {
        // Hard vertical edge + diagonal + fine checker: the
        // content that made the old one-step blur blocky.
        let s = markhor_render::new_surface(w, h);
        let ctx = cairo::Context::new(&s).unwrap();
        for y in 0..h {
            for x in 0..w {
                let checker = ((x / 8) + (y / 8)) % 2 == 0;
                let v = if x + y > w {
                    if checker { 0.95 } else { 0.75 }
                } else if checker { 0.05 } else { 0.25 };
                ctx.set_source_rgb(v, v * 0.6, 1.0 - v);
                ctx.rectangle(x as f64, y as f64, 1.0, 1.0);
                let _ = ctx.fill();
            }
        }
        drop(ctx);
        s.flush();
        s
    }

    #[test]
    fn lock_blur_is_gaussian_not_pixelated() {
        let mut src = synthetic(640, 400);
        let mut blurred = lock_blur(&src, 640, 400, 16);
        assert_eq!((blurred.width(), blurred.height()), (640, 400));
        // Gradients must not concentrate on the 16px grid.
        let (grid, off) = blur_grid_gradients(&mut blurred, 16);
        assert!(off > 0.0, "blur erased all structure grid={grid} off={off} src_grid={:?}", blur_grid_gradients(&mut src, 16));
        assert!(
            grid / off < 1.6,
            "grid-concentrated gradients = pixelation: grid={grid:.2} off={off:.2}"
        );
        // No hard step anywhere: max adjacent delta small.
        blurred.flush();
        let stride = blurred.stride() as usize;
        let data = blurred.data().unwrap();
        let mut max_d = 0i32;
        for y in (0..400usize).step_by(3) {
            for x in 1..640usize {
                let i = row * stride + x * 4;
                for c in 0..3 {
                    max_d = max_d.max((data[i + c] as i32 - data[i - 4 + c] as i32).abs());
                }
            }
        }
        assert!(max_d <= 24, "hard step survives blur: {max_d}/255 grid={grid:.2} off={off:.2}");
    }

    #[test]
    fn lock_blur_small_and_odd_sizes() {
        for (w, h, d) in [(320, 200, 16), (801, 601, 16), (128, 96, 32), (64, 64, 2)] {
            let src = synthetic(w, h);
            let out = lock_blur(&src, w, h, d);
            assert_eq!((out.width(), out.height()), (w, h));
        }
    }
    #[test]
    fn pam_fallback_only_for_broken_service() {
        assert_eq!(pam_classify(0, 0), PamOutcome::Ok);
        assert_eq!(pam_classify(7, -1), PamOutcome::Refused); // wrong pw/faillock
        assert_eq!(pam_classify(0, 13), PamOutcome::Refused); // acct expired
        assert_eq!(pam_classify(3, -1), PamOutcome::Unavailable);
        assert_eq!(pam_classify(4, -1), PamOutcome::Unavailable);
        assert_eq!(pam_classify(12, -1), PamOutcome::Unavailable);
    }
}
