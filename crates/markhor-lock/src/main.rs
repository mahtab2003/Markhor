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
    let pw = PASSWORD.lock().unwrap().clone();
    let responses = libc_malloc_responses(num_msg as usize);
    if responses.is_null() {
        return 19; // PAM_BUF_ERR
    }
    for i in 0..num_msg as usize {
        let m = *msg.add(i);
        let style = (*m).msg_style;
        let r = responses.add(i);
        if style == 1 || style == 2 {
            // PAM_PROMPT_ECHO_OFF / ON: answer with the password.
            let cstr = CString::new(pw.clone()).unwrap_or_default();
            (*r).resp = cstr.into_raw();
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

fn verify_pam(user: &str, password: &str) -> bool {
    // Use the shipped "markhor" service (pam_unix only, installed by the
    // package at /etc/pam.d/markhor) when it exists; otherwise "login".
    // (Trying both would double PAM's built-in failure delay.)
    let service = if std::path::Path::new("/etc/pam.d/markhor").exists() {
        "markhor"
    } else {
        "login"
    };
    verify_pam_service(user, password, service)
}

fn verify_pam_service(user: &str, password: &str, service_name: &str) -> bool {
    let dbg = std::env::var("MARKHOR_LOCK_DEBUG").is_ok();
    if dbg { eprintln!("[markhor-lock] pam service {} start", service_name); }
    *PASSWORD.lock().unwrap() = password.to_string();
    let service = CString::new(service_name).unwrap();
    let user_c = match CString::new(user) {
        Ok(u) => u,
        Err(_) => return false,
    };
    let conv = PamConv {
        conv: Some(conv_fn),
        appdata_ptr: std::ptr::null_mut(),
    };
    let mut handle: *mut c_void = std::ptr::null_mut();
    let rc = unsafe { pam_start(service.as_ptr(), user_c.as_ptr(), &conv, &mut handle) };
    if rc != 0 || handle.is_null() {
        return false;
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
    auth == 0 && acct == 0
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
    verify_pam(user, password) || verify_unix_chkpwd(password)
}

// --- UI ----------------------------------------------------------------------

struct Lock {
    conn: Conn,
    win: Window,
    w: i32,
    h: i32,
    theme: LiveTheme,
    user: String,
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
    fn build_bg(&mut self, spec: &markhor_theme::wallpaper::Spec) {
        self.bg_for = Some(format!(
            "{}|{}",
            spec.key(),
            self.theme.theme.colors.wallpaper_fallback
        ));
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
        let cx = w as f64 / 2.0;
        let cy = h as f64 / 2.0 - 90.0;
        let date_line = std::process::Command::new("date")
            .arg("+%A, %B %-d")
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        let clock = std::process::Command::new("date")
            .arg("+%H:%M")
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        let date_size = m.font_size + 6.0;
        let clock_size = m.font_size * 4.5;
        let initial: String = self.user.chars().next().unwrap_or('?').to_uppercase().collect();
        let dots = "•".repeat(self.entry.chars().count().min(32));
        let shown = if dots.is_empty() { "Enter Password".to_string() } else { dots };
        // Measure on a scratch context so node bounds hug the
        // text (dock-label pattern, v0.0.41).
        let scratch = markhor_render::new_surface(4, 4);
        let sctx = cairo::Context::new(&scratch).unwrap();
        let (date_tw, date_th) = markhor_render::text_size(&sctx, &m.font_family, date_size, markhor_render::Weight::Semibold, &date_line);
        let (clock_tw, clock_th) = markhor_render::text_size(&sctx, &m.font_family, clock_size, markhor_render::Weight::Bold, &clock);
        let (user_tw, user_th) = markhor_render::text_size(&sctx, &m.font_family, m.font_size + 7.0, markhor_render::Weight::Semibold, &self.user);
        let (msg_tw, msg_th) = markhor_render::text_size(&sctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, &self.message);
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
        let pw_w = 300.0f64;
        let pw_y = cy + 100.0;
        let ver = |tag: &str, extra: &dyn Fn(&mut VersionBuilder)| -> u64 {
            let mut v = VersionBuilder::new();
            v.str(tag).u64(gen).str(&t.mode);
            extra(&mut v);
            v.finish()
        };
        let specs = vec![
            NodeSpec::new(1, Bounds::new(0, 0, w, h), ver("lock-backdrop", &|v: &mut VersionBuilder| {
                v.str(self.bg_for.as_deref().unwrap_or("")).bool(self.bg.is_some());
            })),
            NodeSpec::new(2, hug(date_tw, date_th, 54.0), ver("lock-date", &|v: &mut VersionBuilder| { v.str(&date_line); })),
            NodeSpec::new(3, hug(clock_tw, clock_th, 54.0 + date_size + 10.0), ver("lock-clock", &|v: &mut VersionBuilder| { v.str(&clock); })),
            NodeSpec::new(4, Bounds::new((cx - 42.0) as i32 - pad, (cy - 42.0) as i32 - pad, 84 + 2 * pad, 84 + 2 * pad),
                ver("lock-avatar", &|v: &mut VersionBuilder| { v.str(&initial); })),
            NodeSpec::new(5, hug(user_tw, user_th, cy + 56.0), ver("lock-user", &|v: &mut VersionBuilder| { v.str(&self.user); })),
            NodeSpec::new(6, Bounds::new((cx - pw_w / 2.0) as i32 - pad, pw_y as i32 - pad, pw_w as i32 + 2 * pad, 34 + 2 * pad),
                ver("lock-pill", &|v: &mut VersionBuilder| { v.str(&shown).bool(self.entry.is_empty()); })),
            NodeSpec::new(7, hug(msg_tw.max(1.0), msg_th.max(1.0), pw_y + 48.0),
                ver("lock-message", &|v: &mut VersionBuilder| { v.str(&self.message); })),
            NodeSpec::new(8, Bounds::new((cx - 28.0) as i32, (pw_y + 96.0) as i32, 56, 56),
                ver("lock-logo", &|_v: &mut VersionBuilder| {})),
        ];
        let user = self.user.clone();
        let message = self.message.clone();
        let entry_empty = self.entry.is_empty();
        let bg = &self.bg;
        let mut scene = std::mem::take(&mut self.scene);
        scene.frame(&self.conn, self.win, w, h, &specs, &mut |id, ctx, nw, nh| {
            // Text on transparent retained rasters: grayscale AA.
            let mut fo = cairo::FontOptions::new().unwrap();
            fo.set_antialias(cairo::Antialias::Gray);
            ctx.set_font_options(&fo);
            match id {
                1 => {
                    if let Some(bg) = bg {
                        let _ = ctx.set_source_surface(bg, 0.0, 0.0);
                        let _ = ctx.paint();
                    } else {
                        let top = t.colors.c(&t.colors.background);
                        let bottom = t.colors.c(&t.colors.accent).with_alpha(0.55);
                        markhor_render::vertical_gradient(ctx, 0.0, 0.0, w as f64, h as f64, top, bottom);
                    }
                }
                2 => {
                    markhor_render::draw_text(ctx, pad as f64, pad as f64, &m.font_family, date_size, markhor_render::Weight::Semibold, Rgba(1.0, 1.0, 1.0, 0.95), &date_line);
                }
                3 => {
                    markhor_render::draw_text(ctx, pad as f64, pad as f64, &m.font_family, clock_size, markhor_render::Weight::Bold, Rgba(1.0, 1.0, 1.0, 0.95), &clock);
                }
                4 => {
                    let c = nw as f64 / 2.0;
                    ctx.arc(c, nh as f64 / 2.0, 42.0, 0.0, std::f64::consts::TAU);
                    markhor_render::set(ctx, t.colors.c(&t.colors.surface).with_alpha(0.9));
                    let _ = ctx.fill();
                    let (tw, th) = markhor_render::text_size(ctx, &m.font_family, m.font_size * 2.3, markhor_render::Weight::Semibold, &initial);
                    markhor_render::draw_text(ctx, c - tw / 2.0, nh as f64 / 2.0 - th / 2.0, &m.font_family, m.font_size * 2.3, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &initial);
                }
                5 => {
                    markhor_render::draw_text(ctx, pad as f64, pad as f64, &m.font_family, m.font_size + 7.0, markhor_render::Weight::Semibold, Rgba(1.0, 1.0, 1.0, 1.0), &user);
                }
                6 => {
                    markhor_render::fill_rounded(ctx, pad as f64, pad as f64, pw_w, 34.0, 17.0, Rgba(1.0, 1.0, 1.0, 0.92));
                    let col = if entry_empty {
                        t.colors.c(&t.colors.text_secondary)
                    } else {
                        t.colors.c(&t.colors.text)
                    };
                    let (_, dth) = markhor_render::text_size(ctx, &m.font_family, m.font_size + 1.0, markhor_render::Weight::Normal, &shown);
                    markhor_render::draw_text_box(ctx, pad as f64, pad as f64 + (34.0 - dth) / 2.0, pw_w, &m.font_family, m.font_size + 1.0, markhor_render::Weight::Normal, col, &shown, true);
                }
                8 => {
                    // White-circle Markhor logo over the blurred
                    // wallpaper (readable on any backdrop).
                    let _ = markhor_render::draw_logo(ctx, 0.0, 0.0, 56.0, true);
                }
                _ => {
                    if !message.is_empty() {
                        markhor_render::draw_text(ctx, pad as f64, pad as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, Rgba(1.0, 1.0, 1.0, 0.95), &message);
                    }
                }
            }
        });
        self.scene = scene;
    }
}

fn keycode_char(detail: u8, state: u16) -> Option<char> {
    let shift = state & 1 != 0;
    let base = match detail {
        24..=33 => "qwertyuiop".chars().nth((detail - 24) as usize),
        38..=46 => "asdfghjkl".chars().nth((detail - 38) as usize),
        52..=58 => "zxcvbnm".chars().nth((detail - 52) as usize),
        10..=19 => "1234567890".chars().nth((detail - 10) as usize),
        65 => Some(' '),
        59 => Some(','),
        60 => Some('.'),
        61 => Some('/'),
        47 => Some(';'),
        48 => Some('\''),
        20 => Some('-'),
        21 => Some('='),
        34 => Some('['),
        35 => Some(']'),
        51 => Some('\\'),
        _ => None,
    }?;
    if shift {
        let shifted = match base {
            '1' => '!',
            '2' => '@',
            '3' => '#',
            '4' => '$',
            '5' => '%',
            '6' => '^',
            '7' => '&',
            '8' => '*',
            '9' => '(',
            '0' => ')',
            '-' => '_',
            '=' => '+',
            ';' => ':',
            '\'' => '"',
            ',' => '<',
            '.' => '>',
            '/' => '?',
            '[' => '{',
            ']' => '}',
            '\\' => '|',
            c => c.to_ascii_uppercase(),
        };
        Some(shifted)
    } else {
        Some(base)
    }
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
    let _ = conn.map_window(win);
    let _ = conn.configure_window(win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
    let _ = conn.set_input_focus(InputFocus::PARENT, win, Time::CURRENT_TIME);
    // Grabs: retry briefly (another client may hold a transient grab).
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
    let _ = conn.grab_pointer(false, win, EventMask::BUTTON_PRESS, GrabMode::ASYNC, GrabMode::ASYNC, win, 0u32, Time::CURRENT_TIME);
    conn.flush().unwrap();

    let mut lock = Lock {
        conn,
        win,
        w: sw as i32,
        h: sh as i32,
        theme,
        user,
        entry: String::new(),
        message: String::new(),
        bg: None,
        bg_for: None,
        scene: markhor_render::scene::Scene::new(),
    };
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
            lock.draw();
            let _ = lock.conn.flush();
        }
        let event = match lock.conn.poll_for_event() {
            Ok(Some(e)) => e,
            Ok(None) => {
                std::thread::sleep(std::time::Duration::from_millis(30));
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
                match e.detail {
                    36 => {
                        // Return: verify.
                        if std::env::var("MARKHOR_LOCK_DEBUG").is_ok() {
                            eprintln!("[markhor-lock] verify attempt for entry {:?}", lock.entry);
                        }
                        let pw = std::mem::take(&mut lock.entry);
                        if verify(&lock.user, &pw) {
                            println!("UNLOCKED");
                            markhor_core::log("markhor-lock", "UNLOCKED");
                            let _ = lock.conn.ungrab_keyboard(Time::CURRENT_TIME);
                            let _ = lock.conn.ungrab_pointer(Time::CURRENT_TIME);
                            let _ = lock.conn.destroy_window(lock.win);
                            let _ = lock.conn.flush();
                            std::process::exit(0);
                        } else {
                            lock.message = "Incorrect password — try again".into();
                            lock.draw();
                        }
                    }
                    22 => {
                        lock.entry.pop();
                        lock.draw();
                    }
                    9 => {} // Escape does nothing on a lock screen.
                    _ => {
                        if state & 4 != 0 && e.detail == 30 {
                            // Ctrl+U clears.
                            lock.entry.clear();
                            lock.draw();
                        } else if std::env::var("MARKHOR_LOCK_DEBUG").is_ok() {
                            eprintln!("[markhor-lock] key detail={} state={} -> {:?}", e.detail, state, keycode_char(e.detail, state));
                            if let Some(ch) = keycode_char(e.detail, state) {
                                if lock.entry.len() < 128 {
                                    lock.entry.push(ch);
                                }
                                lock.message.clear();
                                lock.draw();
                            }
                        } else if let Some(ch) = keycode_char(e.detail, state) {
                            if lock.entry.len() < 128 {
                                lock.entry.push(ch);
                            }
                            lock.message.clear();
                            lock.draw();
                        }
                    }
                }
            }
            _ => {}
        }
        let _ = lock.conn.flush();
    }
}
