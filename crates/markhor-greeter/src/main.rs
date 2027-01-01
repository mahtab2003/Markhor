// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-greeter: Markhor's own LightDM greeter —
//! native X11/Rust (theme/render/appkit, same visual
//! language as markhor-lock), speaking the LightDM
//! greeter protocol through liblightdm-gobject-1.
//! No WebKit, no GTK.
//!
//! liblightdm-gobject is dlopen()ed, not linked: build
//! machines and non-LightDM installs do not have it, and
//! the greeter is opt-in (packaging/greeter/README.md:
//! install the xgreeters desktop, point lightdm.conf
//! greeter-session=markhor-greeter, keep a fallback
//! greeter installed). If the library or daemon is
//! missing the greeter exits non-zero with a GREETER_FAIL
//! line instead of showing a dead login screen.
//!
//! Modes: (no args) real greeter; --demo renders the UI
//! with fixture users/sessions and no daemon (Xvfb
//! proofs; any password just shows the demo message);
//! --check probes for liblightdm-gobject and exits.
//!
//! Honest limits: this VM has no LightDM, so the daemon
//! conversation is proven only at the state-machine level
//! (src/lib.rs tests) plus --demo rendering; a real
//! LightDM seat test is still owed before anyone relies
//! on it. No avatar images, no language/layout chooser,
//! no remote-login sessions, no accessibility menu yet.

use std::collections::VecDeque;
use std::ffi::{c_char, c_int, c_void, CString};
use std::sync::{Arc, Mutex};

use markhor_greeter::{Action, GreeterSession, GreeterState, GreeterUser, Hints, Phase};
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;

fn log(msg: &str) {
    println!("{}", msg);
    markhor_core::log("markhor-greeter", msg);
}

// ---- dlopen FFI -------------------------------------------------------

extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}
const RTLD_NOW: c_int = 2;
const RTLD_GLOBAL: c_int = 0x100;

#[repr(C)]
struct GError {
    domain: u32,
    code: c_int,
    message: *mut c_char,
}
#[repr(C)]
struct GList {
    data: *mut c_void,
    next: *mut GList,
    _prev: *mut GList,
}

type FnGreeterNew = unsafe extern "C" fn() -> *mut c_void;
type FnGreeterBoolErr = unsafe extern "C" fn(*mut c_void, *mut *mut GError) -> c_int;
type FnGreeterStrErr =
    unsafe extern "C" fn(*mut c_void, *const c_char, *mut *mut GError) -> c_int;
type FnGreeterGetBool = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnGreeterGetStr = unsafe extern "C" fn(*mut c_void) -> *const c_char;
type FnGreeterGetInt = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnVoidErr = unsafe extern "C" fn(*mut *mut GError) -> c_int;
type FnBool = unsafe extern "C" fn() -> c_int;
type FnList = unsafe extern "C" fn() -> *mut GList;
type FnUserList = unsafe extern "C" fn(*mut c_void) -> *mut GList;
type FnObjStr = unsafe extern "C" fn(*mut c_void) -> *const c_char;
type FnObjBool = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnSignalConnect = unsafe extern "C" fn(
    *mut c_void,
    *const c_char,
    *const c_void,
    *mut c_void,
    *const c_void,
    c_int,
) -> usize;
type FnMainContextIteration = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type FnMainContextPending = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnGErrorFree = unsafe extern "C" fn(*mut GError);

struct LightDm {
    greeter: *mut c_void,
    connect_sync: FnGreeterBoolErr,
    authenticate: FnGreeterStrErr,
    authenticate_as_guest: FnGreeterBoolErr,
    authenticate_autologin: FnGreeterBoolErr,
    respond: FnGreeterStrErr,
    cancel_authentication: FnGreeterBoolErr,
    cancel_autologin: unsafe extern "C" fn(*mut c_void),
    start_session_sync: FnGreeterStrErr,
    get_is_authenticated: FnGreeterGetBool,
    get_hide_users_hint: Option<FnGreeterGetBool>,
    get_show_manual_login_hint: Option<FnGreeterGetBool>,
    get_has_guest_account_hint: Option<FnGreeterGetBool>,
    get_select_guest_hint: Option<FnGreeterGetBool>,
    get_lock_hint: Option<FnGreeterGetBool>,
    get_select_user_hint: Option<FnGreeterGetStr>,
    get_default_session_hint: Option<FnGreeterGetStr>,
    get_autologin_user_hint: Option<FnGreeterGetStr>,
    get_autologin_timeout_hint: Option<FnGreeterGetInt>,
    user_list_get_instance: unsafe extern "C" fn() -> *mut c_void,
    user_list_get_users: FnUserList,
    user_get_name: Option<FnObjStr>,
    user_get_display_name: Option<FnObjStr>,
    user_get_real_name: Option<FnObjStr>,
    user_get_session: Option<FnObjStr>,
    user_get_logged_in: Option<FnObjBool>,
    get_sessions: FnList,
    session_get_key: FnObjStr,
    session_get_name: FnObjStr,
    get_can_shutdown: Option<FnBool>,
    get_can_restart: Option<FnBool>,
    get_can_suspend: Option<FnBool>,
    shutdown: Option<FnVoidErr>,
    restart: Option<FnVoidErr>,
    suspend: Option<FnVoidErr>,
    signal_connect: FnSignalConnect,
    main_context_iteration: FnMainContextIteration,
    main_context_pending: FnMainContextPending,
    g_error_free: FnGErrorFree,
}

fn dl(handle: *mut c_void, name: &str) -> *mut c_void {
    let c = CString::new(name).unwrap();
    unsafe { dlsym(handle, c.as_ptr()) }
}
fn req<T>(handle: *mut c_void, name: &str) -> Result<T, String> {
    let p = dl(handle, name);
    if p.is_null() {
        Err(format!("missing symbol {}", name))
    } else {
        Ok(unsafe { std::mem::transmute_copy(&p) })
    }
}
fn opt<T>(handle: *mut c_void, name: &str) -> Option<T> {
    let p = dl(handle, name);
    if p.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute_copy(&p) })
    }
}
fn cstr(p: *const c_char) -> Option<String> {
    if p.is_null() {
        None
    } else {
        Some(unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy().to_string())
    }
}

#[derive(Debug)]
enum DmEvent {
    Prompt(String, bool),
    Message(String, bool),
    AuthComplete,
    AutologinExpired,
    Idle,
    Reset,
}

type EventQueue = Arc<Mutex<VecDeque<DmEvent>>>;

extern "C" fn cb_prompt(_g: *mut c_void, text: *const c_char, ty: c_int, data: *mut c_void) {
    // LightDMPromptType: QUESTION=0, SECRET=1.
    let q = unsafe { &*(data as *const EventQueue) };
    q.lock().unwrap().push_back(DmEvent::Prompt(cstr(text).unwrap_or_default(), ty == 1));
}
extern "C" fn cb_message(_g: *mut c_void, text: *const c_char, ty: c_int, data: *mut c_void) {
    // LightDMMessageType: INFO=0, ERROR=1.
    let q = unsafe { &*(data as *const EventQueue) };
    q.lock().unwrap().push_back(DmEvent::Message(cstr(text).unwrap_or_default(), ty == 1));
}
fn cb_simple(data: *mut c_void, kind: u8) {
    let q = unsafe { &*(data as *const EventQueue) };
    q.lock().unwrap().push_back(match kind {
        0 => DmEvent::AuthComplete,
        1 => DmEvent::AutologinExpired,
        2 => DmEvent::Idle,
        _ => DmEvent::Reset,
    });
}
extern "C" fn cb_auth_complete(_g: *mut c_void, d: *mut c_void) { cb_simple(d, 0) }
extern "C" fn cb_autologin(_g: *mut c_void, d: *mut c_void) { cb_simple(d, 1) }
extern "C" fn cb_idle(_g: *mut c_void, d: *mut c_void) { cb_simple(d, 2) }
extern "C" fn cb_reset(_g: *mut c_void, d: *mut c_void) { cb_simple(d, 3) }

impl LightDm {
    fn load() -> Result<LightDm, String> {
        let open = |name: &str| -> *mut c_void {
            let c = CString::new(name).unwrap();
            unsafe { dlopen(c.as_ptr(), RTLD_NOW | RTLD_GLOBAL) }
        };
        let lib = open("liblightdm-gobject-1.so.0");
        if lib.is_null() {
            return Err("liblightdm-gobject-1.so.0 not found (install lightdm)".into());
        }
        let gobject = open("libgobject-2.0.so.0");
        let glib = open("libglib-2.0.so.0");
        if gobject.is_null() || glib.is_null() {
            return Err("libgobject/libglib not found".into());
        }
        let greeter_new: FnGreeterNew = req(lib, "lightdm_greeter_new")?;
        // connect_sync is the current name;
        // connect_to_daemon_sync the older alias.
        let connect_sync: FnGreeterBoolErr = opt(lib, "lightdm_greeter_connect_sync")
            .or_else(|| opt(lib, "lightdm_greeter_connect_to_daemon_sync"))
            .ok_or("missing symbol lightdm_greeter_connect_sync")?;
        Ok(LightDm {
            greeter: unsafe { greeter_new() },
            connect_sync,
            authenticate: req(lib, "lightdm_greeter_authenticate")?,
            authenticate_as_guest: req(lib, "lightdm_greeter_authenticate_as_guest")?,
            authenticate_autologin: req(lib, "lightdm_greeter_authenticate_autologin")?,
            respond: req(lib, "lightdm_greeter_respond")?,
            cancel_authentication: req(lib, "lightdm_greeter_cancel_authentication")?,
            cancel_autologin: req(lib, "lightdm_greeter_cancel_autologin")?,
            start_session_sync: req(lib, "lightdm_greeter_start_session_sync")?,
            get_is_authenticated: req(lib, "lightdm_greeter_get_is_authenticated")?,
            get_hide_users_hint: opt(lib, "lightdm_greeter_get_hide_users_hint"),
            get_show_manual_login_hint: opt(lib, "lightdm_greeter_get_show_manual_login_hint"),
            get_has_guest_account_hint: opt(lib, "lightdm_greeter_get_has_guest_account_hint"),
            get_select_guest_hint: opt(lib, "lightdm_greeter_get_select_guest_hint"),
            get_lock_hint: opt(lib, "lightdm_greeter_get_lock_hint"),
            get_select_user_hint: opt(lib, "lightdm_greeter_get_select_user_hint"),
            get_default_session_hint: opt(lib, "lightdm_greeter_get_default_session_hint"),
            get_autologin_user_hint: opt(lib, "lightdm_greeter_get_autologin_user_hint"),
            get_autologin_timeout_hint: opt(lib, "lightdm_greeter_get_autologin_timeout_hint"),
            user_list_get_instance: req(lib, "lightdm_user_list_get_instance")?,
            user_list_get_users: req(lib, "lightdm_user_list_get_users")?,
            user_get_name: opt(lib, "lightdm_user_get_name"),
            user_get_display_name: opt(lib, "lightdm_user_get_display_name"),
            user_get_real_name: opt(lib, "lightdm_user_get_real_name"),
            user_get_session: opt(lib, "lightdm_user_get_session"),
            user_get_logged_in: opt(lib, "lightdm_user_get_logged_in"),
            get_sessions: req(lib, "lightdm_get_sessions")?,
            session_get_key: req(lib, "lightdm_session_get_key")?,
            session_get_name: req(lib, "lightdm_session_get_name")?,
            get_can_shutdown: opt(lib, "lightdm_get_can_shutdown"),
            get_can_restart: opt(lib, "lightdm_get_can_restart"),
            get_can_suspend: opt(lib, "lightdm_get_can_suspend"),
            shutdown: opt(lib, "lightdm_shutdown"),
            restart: opt(lib, "lightdm_restart"),
            suspend: opt(lib, "lightdm_suspend"),
            signal_connect: req(gobject, "g_signal_connect_data")?,
            main_context_iteration: req(glib, "g_main_context_iteration")?,
            main_context_pending: req(glib, "g_main_context_pending")?,
            g_error_free: req(glib, "g_error_free")?,
        })
    }

    fn err_text(&self, err: *mut GError) -> String {
        if err.is_null() {
            return "unknown LightDM error".into();
        }
        let msg = cstr(unsafe { (*err).message }).unwrap_or_default();
        unsafe { (self.g_error_free)(err) };
        msg
    }
    fn call_bool_err(&self, f: FnGreeterBoolErr) -> Result<(), String> {
        let mut err: *mut GError = std::ptr::null_mut();
        if unsafe { f(self.greeter, &mut err) } != 0 {
            Ok(())
        } else {
            Err(self.err_text(err))
        }
    }
    fn call_str_err(&self, f: FnGreeterStrErr, arg: Option<&str>) -> Result<(), String> {
        let c = arg.map(|s| CString::new(s).unwrap_or_default());
        let ptr = c.as_ref().map(|c| c.as_ptr()).unwrap_or(std::ptr::null());
        let mut err: *mut GError = std::ptr::null_mut();
        if unsafe { f(self.greeter, ptr, &mut err) } != 0 {
            Ok(())
        } else {
            Err(self.err_text(err))
        }
    }
    fn connect_signals(&self, queue: &EventQueue) {
        // Leak one Arc clone as callback user-data; it
        // lives as long as the greeter process.
        let data = Box::into_raw(Box::new(queue.clone())) as *mut c_void;
        for (signal, cb) in [
            ("show-prompt", cb_prompt as *const c_void),
            ("show-message", cb_message as *const c_void),
            ("authentication-complete", cb_auth_complete as *const c_void),
            ("autologin-timer-expired", cb_autologin as *const c_void),
            ("idle", cb_idle as *const c_void),
            ("reset", cb_reset as *const c_void),
        ] {
            let c = CString::new(signal).unwrap();
            unsafe {
                (self.signal_connect)(self.greeter, c.as_ptr(), cb, data,
                    std::ptr::null(), 0)
            };
        }
    }
    fn pump(&self) {
        for _ in 0..64 {
            if unsafe { (self.main_context_pending)(std::ptr::null_mut()) } == 0 {
                break;
            }
            unsafe { (self.main_context_iteration)(std::ptr::null_mut(), 0) };
        }
    }
    fn hints(&self) -> Hints {
        let b = |f: Option<FnGreeterGetBool>| {
            f.map(|f| unsafe { f(self.greeter) } != 0).unwrap_or(false)
        };
        let s = |f: Option<FnGreeterGetStr>| {
            f.and_then(|f| cstr(unsafe { f(self.greeter) }))
                .filter(|v| !v.is_empty())
        };
        Hints {
            hide_users: b(self.get_hide_users_hint),
            show_manual_login: b(self.get_show_manual_login_hint),
            has_guest_account: b(self.get_has_guest_account_hint),
            select_guest: b(self.get_select_guest_hint),
            select_user: s(self.get_select_user_hint),
            default_session: s(self.get_default_session_hint),
            autologin_user: s(self.get_autologin_user_hint),
            autologin_timeout: self.get_autologin_timeout_hint
                .map(|f| unsafe { f(self.greeter) }).unwrap_or(0),
            lock: b(self.get_lock_hint),
        }
    }
    fn users(&self) -> Vec<GreeterUser> {
        let mut out = Vec::new();
        unsafe {
            let list = (self.user_list_get_instance)();
            if list.is_null() {
                return out;
            }
            let mut node = (self.user_list_get_users)(list);
            let mut guard = 0;
            while !node.is_null() && guard < 256 {
                guard += 1;
                let user = (*node).data;
                if !user.is_null() {
                    let name = self.user_get_name
                        .and_then(|f| cstr(f(user))).unwrap_or_default();
                    if !name.is_empty() {
                        let display = self.user_get_display_name
                            .and_then(|f| cstr(f(user)))
                            .filter(|d| !d.is_empty())
                            .or_else(|| self.user_get_real_name
                                .and_then(|f| cstr(f(user))))
                            .filter(|d| !d.is_empty())
                            .unwrap_or_else(|| name.clone());
                        out.push(GreeterUser {
                            name,
                            display,
                            session: self.user_get_session
                                .and_then(|f| cstr(f(user)))
                                .filter(|s| !s.is_empty()),
                            logged_in: self.user_get_logged_in
                                .map(|f| f(user) != 0).unwrap_or(false),
                        });
                    }
                }
                node = (*node).next;
            }
        }
        out
    }
    fn sessions(&self) -> Vec<GreeterSession> {
        let mut out = Vec::new();
        unsafe {
            let mut node = (self.get_sessions)();
            let mut guard = 0;
            while !node.is_null() && guard < 256 {
                guard += 1;
                let sess = (*node).data;
                if !sess.is_null() {
                    if let Some(key) = cstr((self.session_get_key)(sess)) {
                        let name = cstr((self.session_get_name)(sess))
                            .filter(|n| !n.is_empty())
                            .unwrap_or_else(|| key.clone());
                        out.push(GreeterSession { key, name });
                    }
                }
                node = (*node).next;
            }
        }
        out
    }
    fn power(&self, which: &str) -> Result<(), String> {
        let f = match which {
            "shutdown" => self.shutdown,
            "restart" => self.restart,
            _ => self.suspend,
        }
        .ok_or_else(|| format!("{} not available", which))?;
        let mut err: *mut GError = std::ptr::null_mut();
        if unsafe { f(&mut err) } != 0 {
            Ok(())
        } else {
            Err(self.err_text(err))
        }
    }
    fn can(&self, which: &str) -> bool {
        let f = match which {
            "shutdown" => self.get_can_shutdown,
            "restart" => self.get_can_restart,
            _ => self.get_can_suspend,
        };
        f.map(|f| unsafe { f() } != 0).unwrap_or(false)
    }
}

// ---- UI -----------------------------------------------------------------

#[derive(PartialEq, Clone, Copy)]
enum Focus {
    User,
    Entry,
}

struct Ui {
    state: GreeterState,
    focus: Focus,
    hits: Vec<(i32, i32, i32, i32, String)>,
    /// R26: armed-at; expires after 10 s like the lock.
    confirm_power: Option<(&'static str, std::time::Instant)>,
    demo: bool,
    can_shutdown: bool,
    can_restart: bool,
    can_suspend: bool,
    /// R8: server keymap (layout/Caps/numpad), as lock.
    keymap: Option<markhor_appkit::Keymap>,
    autologin_cancelled: bool,
}

impl Ui {
    fn paint(&mut self, w: i32, h: i32) -> cairo::ImageSurface {
        let theme = markhor_theme::LiveTheme::new();
        let m = &theme.metrics;
        let t = &theme.theme;
        let surf = markhor_render::new_surface(w, h);
        let ctx = cairo::Context::new(&surf).expect("cairo");
        // Backdrop: theme gradient (the greeter runs as
        // the lightdm user; per-user wallpaper is not
        // readable before login, so no fake wallpaper).
        let grad = cairo::LinearGradient::new(0.0, 0.0, 0.0, h as f64);
        let top = t.colors.c(&t.colors.wallpaper_fallback);
        let bottom = t.colors.c(&t.colors.background);
        grad.add_color_stop_rgba(0.0, top.0, top.1, top.2, 1.0);
        grad.add_color_stop_rgba(1.0, bottom.0, bottom.1, bottom.2, 1.0);
        let _ = ctx.set_source(&grad);
        ctx.rectangle(0.0, 0.0, w as f64, h as f64);
        let _ = ctx.fill();

        self.hits.clear();
        let card_w = 420.min(w - 32);
        // R8: chips wrap at 4 per row (many users used to
        // squeeze chip_w to nothing) and "Other…" appears
        // when manual login is allowed.
        let chip_count = if self.state.hints.hide_users {
            0
        } else {
            self.state.users.len()
                + usize::from(self.state.hints.show_manual_login
                    && !self.state.users.is_empty())
        };
        let mut rows = chip_count.div_ceil(4) as i32;
        let chip_rows = rows;
        if self.state.use_manual {
            rows += 1;
        }
        let card_h = 262 + rows * (m.field_height + m.spacing_sm) + if rows > 0 { m.spacing_md - m.spacing_sm } else { 0 };
        let cx = (w - card_w) / 2;
        let cy = (h - card_h) / 2;
        markhor_appkit::draw_login_card(&ctx, cx as f64, cy as f64,
            card_w as f64, card_h as f64, m.popover_card_radius,
            t.colors.surface_rgba(), t);
        let mut y = cy + m.card_padding;
        let inner_x = cx + m.card_padding;
        let inner_w = card_w - 2 * m.card_padding;
        markhor_render::draw_text_box(&ctx, inner_x as f64, y as f64,
            inner_w as f64, &m.font_family, m.heading_font_size + 10.0,
            markhor_render::Weight::Bold, t.colors.c(&t.colors.text),
            "Markhor", true);
        y += m.spacing_4xl.max(0) + m.spacing_sm.max(0);
        let now = markhor_appkit::now_local();
        let clock = format!("{:02}:{:02}", now.h, now.mi);
        markhor_render::draw_text_box(&ctx, inner_x as f64, y as f64,
            inner_w as f64, &m.font_family, m.font_size,
            markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary), &clock, true);
        y += m.spacing_2xl.max(0) + m.spacing_xs.max(0);

        if chip_count > 0 {
            let per_row = chip_count.min(4) as i32;
            let chip_w = (inner_w - (per_row - 1) * m.spacing_sm) / per_row.max(1);
            let mut labels: Vec<(String, String, bool)> = self.state.users
                .iter().enumerate().map(|(i, user)| {
                    let label = if user.logged_in {
                        format!("{} \u{2022}", user.display)
                    } else { user.display.clone() };
                    let selected = !self.state.use_manual
                        && !self.state.guest_selected
                        && self.state.selected_user == i;
                    (label, format!("user:{}", i), selected)
                }).collect();
            if self.state.hints.show_manual_login && !self.state.users.is_empty() {
                labels.push(("Other\u{2026}".into(), "manual".into(),
                    self.state.use_manual));
            }
            for (i, (label, action, selected)) in labels.iter().enumerate() {
                let col = (i % 4) as i32;
                let row = (i / 4) as i32;
                let x = inner_x + col * (chip_w + m.spacing_sm);
                let y = y + row * (m.field_height + m.spacing_sm);
                let selected = *selected;
                markhor_render::fill_rounded(&ctx, x as f64, y as f64,
                    chip_w as f64, m.field_height as f64, m.control_radius,
                    if selected { t.colors.accent_pair().0 }
                    else { t.colors.c(&t.colors.background) });
                markhor_render::draw_text_box_vcenter(&ctx, x as f64, y as f64,
                    chip_w as f64, m.field_height as f64, &m.font_family,
                    m.font_size, markhor_render::Weight::Normal,
                    if selected { t.colors.accent_pair().1 }
                    else { t.colors.c(&t.colors.text) },
                    label, true);
                self.hits.push((x, y, chip_w, m.field_height, action.clone()));
            }
            y += chip_rows as i32 * (m.field_height + m.spacing_sm)
                - m.spacing_sm + m.spacing_md;
        }

        if self.state.use_manual {
            let value = self.state.manual_user.clone();
            self.field(&ctx, m, t, inner_x, y, inner_w, &value, "Username",
                self.focus == Focus::User);
            self.hits.push((inner_x, y, inner_w, m.field_height, "field:user".into()));
            y += m.field_height + m.spacing_md;
        }

        let (placeholder, secret) = match &self.state.phase {
            Phase::Prompt { text, secret } => (text.clone(), *secret),
            _ => ("Password".to_string(), true),
        };
        let shown = if secret {
            "•".repeat(self.state.entry.chars().count())
        } else {
            self.state.entry.clone()
        };
        self.field(&ctx, m, t, inner_x, y, inner_w, &shown, &placeholder,
            self.focus == Focus::Entry);
        self.hits.push((inner_x, y, inner_w, m.field_height, "field:entry".into()));
        y += m.field_height + m.spacing_md;

        if !self.state.message.is_empty() {
            let msg = self.state.message.clone();
            markhor_render::draw_text_box(&ctx, inner_x as f64, y as f64,
                inner_w as f64, &m.font_family, m.font_size,
                markhor_render::Weight::Normal,
                if self.state.message_is_error {
                    markhor_appkit::error_ink(t)
                } else {
                    t.colors.c(&t.colors.text_secondary)
                },
                &msg, true);
        }
        y += m.spacing_xl.max(0) + m.spacing_xs.max(0);

        let session_label = self.state.sessions.get(self.state.session_idx)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "Default session".into());
        let btn_w = (inner_w - 2 * m.spacing_sm) / 3;
        self.button(&ctx, m, t, inner_x, y, btn_w, &session_label, false);
        self.hits.push((inner_x, y, btn_w, m.button_height, "session".into()));
        if self.state.hints.has_guest_account {
            let gx = inner_x + btn_w + m.spacing_sm;
            self.button(&ctx, m, t, gx, y, btn_w, "Guest", self.state.guest_selected);
            self.hits.push((gx, y, btn_w, m.button_height, "guest".into()));
        }
        let lx = inner_x + inner_w - btn_w;
        let login_label = match self.state.phase {
            Phase::Authenticating => "Logging in…",
            Phase::Authenticated => "Starting…",
            _ => "Log In",
        };
        self.button(&ctx, m, t, lx, y, btn_w, login_label, true);
        self.hits.push((lx, y, btn_w, m.button_height, "login".into()));

        let mut px = w - m.card_padding;
        for (which, label, can) in [
            ("shutdown", "Shut Down", self.can_shutdown),
            ("restart", "Restart", self.can_restart),
            ("suspend", "Sleep", self.can_suspend),
        ] {
            if !can && !self.demo {
                continue;
            }
            let bw = 110;
            px -= bw;
            let armed = self.confirm_power.map(|(w2, _)| w2) == Some(which);
            let text = if armed { "Confirm?" } else { label };
            self.button(&ctx, m, t, px, h - m.card_padding - m.button_height,
                bw, text, armed);
            self.hits.push((px, h - m.card_padding - m.button_height,
                bw, m.button_height, format!("power:{}", which)));
            px -= m.spacing_sm;
        }
        surf
    }

    fn field(&self, ctx: &cairo::Context, m: &markhor_theme::Metrics,
             t: &markhor_theme::Theme, x: i32, y: i32, w: i32,
             value: &str, placeholder: &str, focused: bool) {
        markhor_render::fill_rounded(ctx, x as f64, y as f64, w as f64,
            m.field_height as f64, m.control_radius, t.colors.c(&t.colors.background));
        if focused {
            markhor_render::set(ctx, t.colors.c(&t.colors.accent));
            ctx.set_line_width(m.focus_ring_width);
            markhor_render::rounded_rect(ctx, x as f64 + 1.0, y as f64 + 1.0,
                w as f64 - 2.0, m.field_height as f64 - 2.0, m.control_radius);
            let _ = ctx.stroke();
        }
        let (text, color) = if value.is_empty() {
            (placeholder, t.colors.c(&t.colors.text_secondary))
        } else {
            (value, t.colors.c(&t.colors.text))
        };
        markhor_render::draw_text_box_vcenter(ctx, (x + 12) as f64, y as f64,
            (w - 24) as f64, m.field_height as f64, &m.font_family,
            m.font_size, markhor_render::Weight::Normal, color, text, false);
    }

    fn button(&self, ctx: &cairo::Context, m: &markhor_theme::Metrics,
              t: &markhor_theme::Theme, x: i32, y: i32, w: i32,
              label: &str, primary: bool) {
        // Phase 6: filled_pair, not raw accent + readable_on
        // (dark accent #409cff gave black ink on blue).
        markhor_render::fill_rounded(ctx, x as f64, y as f64, w as f64,
            m.button_height as f64, m.control_radius,
            if primary { t.colors.accent_pair().0 }
            else { t.colors.c(&t.colors.background) });
        markhor_render::draw_text_box_vcenter(ctx, x as f64, y as f64,
            w as f64, m.button_height as f64, &m.font_family, m.font_size,
            markhor_render::Weight::Normal,
            if primary { t.colors.accent_pair().1 }
            else { t.colors.c(&t.colors.text) },
            label, true);
    }

    fn hit(&self, x: i32, y: i32) -> Option<String> {
        self.hits.iter().rev()
            .find(|(hx, hy, hw, hh, _)| x >= *hx && x < hx + hw && y >= *hy && y < hy + hh)
            .map(|h| h.4.clone())
    }
}

fn demo_state() -> GreeterState {
    GreeterState::new(
        vec![
            GreeterUser { name: "alex".into(), display: "Alex".into(),
                session: Some("markhor".into()), logged_in: false },
            GreeterUser { name: "sam".into(), display: "Sam".into(),
                session: Some("xfce".into()), logged_in: false },
        ],
        vec![
            GreeterSession { key: "markhor".into(), name: "Markhor".into() },
            GreeterSession { key: "xfce".into(), name: "Xfce".into() },
        ],
        Hints { has_guest_account: true, show_manual_login: true,
            default_session: Some("markhor".into()), ..Default::default() },
    )
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let demo = args.iter().any(|a| a == "--demo");
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("markhor-greeter — Markhor LightDM greeter (native X11, liblightdm-gobject)");
        println!("  (no args)  real greeter (needs LightDM + liblightdm-gobject-1)");
        println!("  --demo     fixture UI, no daemon (proofs)");
        println!("  --check    probe liblightdm-gobject and exit");
        return;
    }
    if args.iter().any(|a| a == "--check") {
        match LightDm::load() {
            Ok(_) => println!("GREETER_CHECK liblightdm-gobject=present"),
            Err(e) => {
                println!("GREETER_CHECK liblightdm-gobject=missing ({})", e);
                std::process::exit(2);
            }
        }
        return;
    }

    let queue: EventQueue = Arc::new(Mutex::new(VecDeque::new()));
    let (dm, state) = if demo {
        (None, demo_state())
    } else {
        let dm = match LightDm::load() {
            Ok(dm) => dm,
            Err(e) => {
                log(&format!("GREETER_FAIL {}", e));
                std::process::exit(1);
            }
        };
        dm.connect_signals(&queue);
        if let Err(e) = dm.call_bool_err(dm.connect_sync) {
            log(&format!("GREETER_FAIL connect {}", e));
            std::process::exit(1);
        }
        let hints = dm.hints();
        let users = dm.users();
        let sessions = dm.sessions();
        log(&format!(
            "GREETER_READY users={} sessions={} hide_users={} guest={} autologin_timeout={}",
            users.len(), sessions.len(), hints.hide_users,
            hints.has_guest_account, hints.autologin_timeout));
        let state = GreeterState::new(users, sessions, hints);
        (Some(dm), state)
    };
    if demo {
        log("GREETER_DEMO_READY users=2 sessions=2");
    }

    let mut ui = Ui {
        focus: if state.use_manual { Focus::User } else { Focus::Entry },
        state,
        hits: Vec::new(),
        confirm_power: None,
        demo,
        can_shutdown: dm.as_ref().map(|d| d.can("shutdown")).unwrap_or(false),
        can_restart: dm.as_ref().map(|d| d.can("restart")).unwrap_or(false),
        can_suspend: dm.as_ref().map(|d| d.can("suspend")).unwrap_or(false),
        keymap: None,
        autologin_cancelled: false,
    };

    // Fullscreen window on the greeter seat (no WM).
    let (conn, screen) = markhor_x11::connect().expect("connect to X server");
    let root = markhor_x11::root(&conn, screen);
    let (mut w, mut h) = {
        let (sw, sh) = markhor_x11::screen_size(&conn, screen);
        (sw as i32, sh as i32)
    };
    if let Ok(g) = std::env::var("MARKHOR_GREETER_GEOMETRY") {
        let parts: Vec<i32> = g.split(',').filter_map(|s| s.parse().ok()).collect();
        if parts.len() == 2 {
            // R26: negative/huge values wrapped through
            // `as u16` into a broken window.
            w = parts[0].clamp(320, 16384);
            h = parts[1].clamp(240, 16384);
        }
    }
    let win = conn.generate_id().expect("window id");
    let depth = conn.setup().roots[screen].root_depth;
    let visual = conn.setup().roots[screen].root_visual;
    conn.create_window(depth, win, root, 0, 0, w as u16, h as u16, 0,
        WindowClass::INPUT_OUTPUT, visual,
        &CreateWindowAux::new()
            .background_pixel(0x1a1a2e)
            .override_redirect(1)
            .event_mask(EventMask::EXPOSURE | EventMask::KEY_PRESS
                | EventMask::BUTTON_PRESS | EventMask::STRUCTURE_NOTIFY))
        .expect("create greeter window");
    let _ = conn.change_property8(PropMode::REPLACE, win, AtomEnum::WM_NAME,
        AtomEnum::STRING, b"Markhor Greeter");
    ui.keymap = markhor_appkit::Keymap::load(&conn);
    conn.map_window(win).expect("map greeter window");
    let _ = conn.set_input_focus(InputFocus::PARENT, win, x11rb::CURRENT_TIME);
    let _ = conn.flush();

    let run_action = |ui: &mut Ui, action: Option<Action>| {
        let Some(action) = action else { return };
        if ui.demo {
            ui.state.on_reset();
            ui.state.message = "Demo mode — no LightDM daemon connected".into();
            ui.state.message_is_error = false;
            log("GREETER_DEMO_ACTION (no daemon)");
            return;
        }
        let dm = dm.as_ref().expect("dm in real mode");
        let result = match &action {
            Action::Authenticate(user) => {
                unsafe { (dm.cancel_autologin)(dm.greeter) };
                dm.call_str_err(dm.authenticate, user.as_deref())
            }
            Action::AuthenticateGuest => dm.call_bool_err(dm.authenticate_as_guest),
            Action::AuthenticateAutologin => dm.call_bool_err(dm.authenticate_autologin),
            Action::Respond(answer) => dm.call_str_err(dm.respond, Some(answer)),
            Action::CancelAuthentication => dm.call_bool_err(dm.cancel_authentication),
            Action::StartSession(session) => {
                match dm.call_str_err(dm.start_session_sync, session.as_deref()) {
                    Ok(()) => {
                        log("GREETER_SESSION_STARTED");
                        Ok(())
                    }
                    Err(e) => Err(e),
                }
            }
        };
        if let Err(e) = result {
            // Never log the action payload (may hold a
            // password); only the daemon error text.
            log(&format!("GREETER_ACTION_FAIL {}", e));
            ui.state.on_reset();
            ui.state.message = e;
            ui.state.message_is_error = true;
        }
    };

    let mut dirty = true;
    let mut last_minute = -1i32;
    loop {
        if let Some(dm) = &dm {
            dm.pump();
        }
        let events: Vec<DmEvent> = queue.lock().unwrap().drain(..).collect();
        for ev in events {
            dirty = true;
            match ev {
                DmEvent::Prompt(text, secret) => {
                    let action = ui.state.on_show_prompt(&text, secret);
                    run_action(&mut ui, action);
                }
                DmEvent::Message(text, is_error) => {
                    ui.state.on_show_message(&text, is_error);
                }
                DmEvent::AuthComplete => {
                    let authenticated = dm.as_ref()
                        .map(|d| unsafe { (d.get_is_authenticated)(d.greeter) } != 0)
                        .unwrap_or(false);
                    log(&format!("GREETER_AUTH_COMPLETE authenticated={}", authenticated));
                    let action = ui.state.on_authentication_complete(authenticated);
                    run_action(&mut ui, action);
                }
                DmEvent::AutologinExpired => {
                    let action = ui.state.on_autologin_expired();
                    run_action(&mut ui, action);
                }
                DmEvent::Idle => log("GREETER_IDLE"),
                DmEvent::Reset => {
                    ui.state.on_reset();
                    ui.focus = Focus::Entry;
                }
            }
        }

        if ui.confirm_power
            .map(|(_, at)| at.elapsed() > std::time::Duration::from_secs(10))
            .unwrap_or(false) {
            ui.confirm_power = None;
            dirty = true;
        }
        let minute = markhor_appkit::now_local().mi as i32;
        if minute != last_minute {
            last_minute = minute;
            dirty = true;
        }
        if dirty {
            let mut surf = ui.paint(w, h);
            markhor_render::present(&conn, win, &mut surf, 0, 0);
            let _ = conn.flush();
            dirty = false;
        }

        match conn.poll_for_event() {
            Ok(Some(Event::Expose(_))) => dirty = true,
            Ok(Some(Event::ConfigureNotify(e))) => {
                if e.width as i32 != w || e.height as i32 != h {
                    w = e.width as i32;
                    h = e.height as i32;
                    dirty = true;
                }
            }
            Ok(Some(Event::ButtonPress(e))) => {
                dirty = true;
                // R8: first interaction cancels the autologin
                // timer (it used to fire mid-typing and race
                // the manual login).
                if !ui.autologin_cancelled {
                    ui.autologin_cancelled = true;
                    if let Some(dm) = &dm {
                        unsafe { (dm.cancel_autologin)(dm.greeter) };
                    }
                }
                if let Some(hit) = ui.hit(e.event_x as i32, e.event_y as i32) {
                    if let Some(idx) = hit.strip_prefix("user:") {
                        if let Ok(i) = idx.parse::<usize>() {
                            ui.state.select_user(i);
                            ui.focus = Focus::Entry;
                        }
                    } else if let Some(which) = hit.strip_prefix("power:") {
                        let which: &'static str = match which {
                            "shutdown" => "shutdown",
                            "restart" => "restart",
                            _ => "suspend",
                        };
                        if ui.confirm_power.map(|(w2, _)| w2) == Some(which) {
                            ui.confirm_power = None;
                            if ui.demo {
                                ui.state.message = "Demo mode — power action not sent".into();
                            } else if let Some(dm) = &dm {
                                if let Err(e) = dm.power(which) {
                                    ui.state.message = e;
                                    ui.state.message_is_error = true;
                                }
                            }
                        } else {
                            ui.confirm_power =
                                Some((which, std::time::Instant::now()));
                        }
                    } else {
                        match hit.as_str() {
                            "manual" => {
                                ui.state.use_manual_login();
                                ui.focus = Focus::User;
                            }
                            "field:user" => ui.focus = Focus::User,
                            "field:entry" => ui.focus = Focus::Entry,
                            "session" => ui.state.cycle_session(true),
                            "guest" => ui.state.set_guest(!ui.state.guest_selected),
                            "login" => {
                                let action = ui.state.submit();
                                run_action(&mut ui, action);
                            }
                            _ => {}
                        }
                    }
                }
            }
            Ok(Some(Event::KeyPress(e))) => {
                dirty = true;
                ui.confirm_power = None;
                if !ui.autologin_cancelled {
                    ui.autologin_cancelled = true;
                    if let Some(dm) = &dm {
                        unsafe { (dm.cancel_autologin)(dm.greeter) };
                    }
                }
                // R8: keymap decode; Ctrl/Alt never insert.
                let state: u16 = e.state.into();
                if state & 0x0c != 0 {
                    // Ctrl or Alt combo: not text input.
                } else {
                match ui.keymap.as_ref()
                    .and_then(|km| km.decode(e.detail, state))
                    .or_else(|| markhor_appkit::decode_key(e.detail, state)) {
                    Some(markhor_appkit::Key::Enter) => {
                        if ui.focus == Focus::User {
                            ui.focus = Focus::Entry;
                        } else {
                            let action = ui.state.submit();
                            run_action(&mut ui, action);
                        }
                    }
                    Some(markhor_appkit::Key::Escape) => {
                        let action = ui.state.cancel();
                        run_action(&mut ui, action);
                    }
                    Some(markhor_appkit::Key::Tab) => {
                        ui.focus = if ui.focus == Focus::User || !ui.state.use_manual {
                            Focus::Entry
                        } else {
                            Focus::User
                        };
                    }
                    Some(markhor_appkit::Key::Up) => {
                        if ui.state.selected_user > 0 {
                            let i = ui.state.selected_user - 1;
                            ui.state.select_user(i);
                        }
                    }
                    Some(markhor_appkit::Key::Down) => {
                        let i = ui.state.selected_user + 1;
                        ui.state.select_user(i);
                    }
                    Some(markhor_appkit::Key::Backspace) => {
                        if ui.focus == Focus::User {
                            ui.state.manual_user.pop();
                        } else {
                            ui.state.entry.pop();
                        }
                    }
                    Some(markhor_appkit::Key::Char(c)) => {
                        // R26: caps like the lock screen (held
                        // key grew the entry without bound).
                        if ui.focus == Focus::User {
                            if ui.state.manual_user.chars().count() < 64 {
                                ui.state.manual_user.push(c);
                            }
                        } else if ui.state.entry.chars().count() < 128 {
                            ui.state.entry.push(c);
                        }
                    }
                    _ => {}
                }
                }
            }
            Ok(Some(_)) => {}
            Ok(None) => markhor_x11::wait_readable(&conn, 50),
            Err(e) => {
                log(&format!("GREETER_FAIL X connection lost {}", e));
                std::process::exit(1);
            }
        }
    }
}
