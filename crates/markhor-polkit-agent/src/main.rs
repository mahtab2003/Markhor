// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-polkit-agent — the macOS-style polkit authentication
//! agent (v0.0.230, owner round 2 slice 7; audit C §5/C6,
//! audit E E2.1#1). Replaces the lxpolkit GTK dialog as
//! markhor-session's first-choice agent; lxpolkit remains the
//! fallback when registration fails.
//!
//! Security contract: this agent NEVER verifies a
//! password itself and never decides success. It relays
//! the entered password only to polkit's setuid helper
//! (polkit-agent-helper-1), which does PAM as root and
//! reports to polkitd with the challenge cookie. The
//! password lives only in the entry buffer and the
//! helper's stdin pipe; it is never logged, stored, or
//! shown (masked dots), and buffers are zeroed
//! best-effort after submit/cancel. Polkit policy is
//! untouched — when a prompt appears is polkitd's call.
//!
//! Modes:
//!   (no args)        register on the system bus for this
//!                    logind session and serve challenges.
//!                    Prints POLKIT_AGENT_READY subject=…
//!                    or POLKIT_AGENT_REGISTER_FAILED …
//!                    and exits 2 (markhor-session then starts
//!                    the fallback agent).
//!   --simulate …     proof harness: show the sheet for a
//!                    fabricated BeginAuthentication
//!                    payload against a fake helper
//!                    (MARKHOR_POLKIT_HELPER), print
//!                    SIMULATE_RESULT …, exit. No D-Bus,
//!                    no real authentication. The helper
//!                    override is honoured ONLY here.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;

use markhor_polkit_agent::{
    avatar_candidates, clean_prompt, display_message, expand_identities,
    parse_group, parse_helper_line, parse_passwd, shake_offset,
    sheet_geometry, zeroize, HelperLine, Identity, SheetGeom,
};
use markhor_theme::LiveTheme;

type Conn = markhor_x11::Conn;

const AGENT_PATH: &str = "/org/markhor/PolicyKit1/AuthenticationAgent";
/// Wrong-password retries inside one BeginAuthentication
/// (polkit allows respawning the helper with the same
/// cookie); after this many failures the challenge fails.
const MAX_ATTEMPTS: u32 = 3;
/// Total helper spawns per challenge (retries + identity
/// switches + dead-helper respawns) — a hard stop so a
/// broken helper can never spin.
const MAX_HELPER_SPAWNS: u32 = 8;
/// Failure shake duration (ms); amplitude is spacing_md.
const SHAKE_MS: u64 = 400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AuthOutcome {
    Success,
    Failed,
    Cancelled,
}

impl AuthOutcome {
    fn as_str(&self) -> &'static str {
        match self {
            AuthOutcome::Success => "success",
            AuthOutcome::Failed => "failed",
            AuthOutcome::Cancelled => "cancelled",
        }
    }
}

/// D-Bus errors returned from BeginAuthentication, with
/// polkit's own error names.
#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.PolicyKit1.Error")]
enum AuthError {
    Failed(String),
    Cancelled(String),
}

struct Challenge {
    action_id: String,
    message: String,
    icon_name: String,
    cookie: String,
    identities: Vec<Identity>,
    reply: Sender<AuthOutcome>,
}

enum UiMsg {
    Begin(Box<Challenge>),
    Cancel(String),
}

enum HelperCmd {
    Submit(String),
    Abort,
}

enum HelperEvent {
    Prompt { gen: u64, echo_off: bool, prompt: String },
    Info { gen: u64, text: String },
    ErrorMsg { gen: u64, text: String },
    Success { gen: u64 },
    Failure { gen: u64 },
    Died { gen: u64, why: String },
}

impl HelperEvent {
    fn gen(&self) -> u64 {
        match self {
            HelperEvent::Prompt { gen, .. }
            | HelperEvent::Info { gen, .. }
            | HelperEvent::ErrorMsg { gen, .. }
            | HelperEvent::Success { gen }
            | HelperEvent::Failure { gen }
            | HelperEvent::Died { gen, .. } => *gen,
        }
    }
}

// --- Identity resolution ---------------------------------------------------

/// AccountsService lookup (avatar file / real name) over a
/// fresh system-bus connection. Any failure is None —
/// passwd GECOS + ~/.face already covered the common case.
fn accountsservice_user(username: &str) -> Option<(Option<String>, Option<String>)> {
    let conn = zbus::blocking::Connection::system().ok()?;
    let accounts = zbus::blocking::Proxy::new(
        &conn,
        "org.freedesktop.Accounts",
        "/org/freedesktop/Accounts",
        "org.freedesktop.Accounts",
    )
    .ok()?;
    let path: zbus::zvariant::OwnedObjectPath =
        accounts.call("FindUserByName", &(username,)).ok()?;
    let props = zbus::blocking::Proxy::new(
        &conn,
        "org.freedesktop.Accounts",
        path.as_str(),
        "org.freedesktop.DBus.Properties",
    )
    .ok()?;
    let get = |name: &str| -> Option<String> {
        let v: zbus::zvariant::OwnedValue =
            props.call("Get", &("org.freedesktop.Accounts.User", name)).ok()?;
        String::try_from(v).ok().filter(|s| !s.is_empty())
    };
    Some((get("IconFile"), get("RealName")))
}

/// Resolve polkit's raw identities into sheet identities
/// with full names and avatar files.
fn resolve_identities(raw: &[(String, u32)]) -> Vec<Identity> {
    let passwd = parse_passwd(
        &std::fs::read_to_string("/etc/passwd").unwrap_or_default(),
    );
    let groups = parse_group(
        &std::fs::read_to_string("/etc/group").unwrap_or_default(),
    );
    let current = std::env::var("USER").unwrap_or_default();
    let mut ids = expand_identities(raw, &passwd, &groups, &current);
    for id in &mut ids {
        id.avatar = avatar_candidates(&id.home, &id.username)
            .into_iter()
            .find(|p| p.is_file());
        if id.avatar.is_none() || id.full_name == id.username {
            if let Some((icon, real)) = accountsservice_user(&id.username) {
                if id.avatar.is_none() {
                    id.avatar = icon
                        .map(std::path::PathBuf::from)
                        .filter(|p| p.is_file());
                }
                if id.full_name == id.username {
                    if let Some(real) = real {
                        id.full_name = real;
                    }
                }
            }
        }
    }
    ids
}

// --- Helper relay ------------------------------------------------------------

/// The setuid helper path. Distro layouts differ; the
/// override env is honoured only in --simulate mode (a
/// production agent must never relay a password to an
/// env-chosen binary).
fn helper_path(simulate: bool) -> Option<String> {
    if simulate {
        if let Ok(p) = std::env::var("MARKHOR_POLKIT_HELPER") {
            if !p.is_empty() {
                return Some(p);
            }
        }
    }
    for cand in [
        "/usr/lib/polkit-1/polkit-agent-helper-1",
        "/usr/libexec/polkit-1/polkit-agent-helper-1",
        "/usr/lib/polkit-agent-helper-1",
    ] {
        if std::path::Path::new(cand).exists() {
            return Some(cand.to_string());
        }
    }
    None
}

/// Spawn the helper for `username`, write the cookie, and
/// relay its line protocol as events. The thread owns the
/// child; Abort (or channel drop) kills it. The password
/// arrives by value, is written to the helper's stdin,
/// and is zeroed immediately after.
fn spawn_helper(
    gen: u64,
    username: String,
    mut cookie: String,
    path: String,
    ev_tx: Sender<HelperEvent>,
) -> Sender<HelperCmd> {
    let (cmd_tx, cmd_rx) = std::sync::mpsc::channel::<HelperCmd>();
    std::thread::spawn(move || {
        let spawned = Command::new(&path)
            .arg(&username)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let mut child: Child = match spawned {
            Ok(c) => c,
            Err(e) => {
                let _ = ev_tx.send(HelperEvent::Died {
                    gen,
                    why: format!("helper spawn failed: {e}"),
                });
                return;
            }
        };
        let mut stdin = child.stdin.take().expect("helper stdin");
        let stdout = child.stdout.take().expect("helper stdout");
        // Cookie first line, then the PAM conversation.
        let cookie_line = format!("{cookie}\n");
        let wrote = stdin
            .write_all(cookie_line.as_bytes())
            .and_then(|_| stdin.flush());
        zeroize(&mut cookie);
        if wrote.is_err() {
            let _ = child.kill();
            let _ = child.wait();
            let _ = ev_tx.send(HelperEvent::Died {
                gen,
                why: "helper closed its stdin".into(),
            });
            return;
        }
        let mut reader = BufReader::new(stdout);
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => {
                    let _ = child.wait();
                    let _ = ev_tx.send(HelperEvent::Died {
                        gen,
                        why: "helper exited without a result".into(),
                    });
                    return;
                }
                Ok(_) => {}
            }
            match parse_helper_line(&line) {
                HelperLine::PromptEchoOff(prompt)
                | HelperLine::PromptEchoOn(prompt) => {
                    let echo_off =
                        line.starts_with("PAM_PROMPT_ECHO_OFF");
                    if ev_tx
                        .send(HelperEvent::Prompt { gen, echo_off, prompt })
                        .is_err()
                    {
                        let _ = child.kill();
                        let _ = child.wait();
                        return;
                    }
                    match cmd_rx.recv() {
                        Ok(HelperCmd::Submit(mut secret)) => {
                            let mut wire = std::mem::take(&mut secret);
                            wire.push('\n');
                            let ok = stdin
                                .write_all(wire.as_bytes())
                                .and_then(|_| stdin.flush())
                                .is_ok();
                            zeroize(&mut wire);
                            zeroize(&mut secret);
                            if !ok {
                                let _ = child.kill();
                                let _ = child.wait();
                                let _ = ev_tx.send(HelperEvent::Died {
                                    gen,
                                    why: "helper closed its stdin".into(),
                                });
                                return;
                            }
                        }
                        Ok(HelperCmd::Abort) | Err(_) => {
                            let _ = child.kill();
                            let _ = child.wait();
                            return;
                        }
                    }
                }
                HelperLine::ErrorMsg(text) => {
                    let _ = ev_tx.send(HelperEvent::ErrorMsg { gen, text });
                }
                HelperLine::TextInfo(text) => {
                    let _ = ev_tx.send(HelperEvent::Info { gen, text });
                }
                HelperLine::Success => {
                    let _ = child.wait();
                    let _ = ev_tx.send(HelperEvent::Success { gen });
                    return;
                }
                HelperLine::Failure => {
                    let _ = child.wait();
                    let _ = ev_tx.send(HelperEvent::Failure { gen });
                    return;
                }
                HelperLine::Unknown(_) => {
                    // Never interpreted; logged by kind only
                    // (the line could echo PAM text).
                    markhor_core::log(
                        "markhor-polkit-agent",
                        "helper sent an unrecognised line (ignored)",
                    );
                }
            }
        }
    });
    cmd_tx
}

// --- D-Bus service -----------------------------------------------------------

struct AgentService {
    tx: Sender<UiMsg>,
}

#[zbus::interface(name = "org.freedesktop.PolicyKit1.AuthenticationAgent")]
impl AgentService {
    fn begin_authentication(
        &self,
        action_id: &str,
        message: &str,
        icon_name: &str,
        details: HashMap<String, String>,
        cookie: &str,
        identities: Vec<(String, HashMap<String, zbus::zvariant::OwnedValue>)>,
    ) -> Result<(), AuthError> {
        let raw: Vec<(String, u32)> = identities
            .iter()
            .filter_map(|(kind, dict)| {
                let key = match kind.as_str() {
                    "unix-user" => "uid",
                    "unix-group" => "gid",
                    _ => return None,
                };
                let id = dict.get(key).and_then(|v| u32::try_from(v).ok())?;
                Some((kind.clone(), id))
            })
            .collect();
        let resolved = resolve_identities(&raw);
        if resolved.is_empty() {
            markhor_core::log(
                "markhor-polkit-agent",
                &format!("AUTH_NO_IDENTITY action={action_id}"),
            );
            return Err(AuthError::Failed(
                "no usable authentication identity".into(),
            ));
        }
        let (reply_tx, reply_rx) = std::sync::mpsc::channel();
        let challenge = Challenge {
            action_id: action_id.to_string(),
            message: display_message(message, &details),
            icon_name: icon_name.to_string(),
            cookie: cookie.to_string(),
            identities: resolved,
            reply: reply_tx,
        };
        if self.tx.send(UiMsg::Begin(Box::new(challenge))).is_err() {
            return Err(AuthError::Failed("agent UI unavailable".into()));
        }
        // Block this zbus thread until the sheet resolves;
        // the UI runs on the X11 loop (markhor-notify pattern).
        match reply_rx.recv() {
            Ok(AuthOutcome::Success) => Ok(()),
            Ok(AuthOutcome::Cancelled) => Err(AuthError::Cancelled(
                "authentication cancelled".into(),
            )),
            _ => Err(AuthError::Failed("authentication failed".into())),
        }
    }

    fn cancel_authentication(&self, cookie: &str) {
        let _ = self.tx.send(UiMsg::Cancel(cookie.to_string()));
    }
}

/// The subject to register for: this logind session when
/// the session manager told us its id (xrdp/DM sessions
/// do), else our own process (polkit resolves its session
/// from /proc). Returns (subject, kind-for-logging).
fn registration_subject(
) -> ((String, HashMap<String, zbus::zvariant::Value<'static>>), &'static str) {
    if let Ok(sid) = std::env::var("XDG_SESSION_ID") {
        if !sid.trim().is_empty() {
            let mut dict = HashMap::new();
            dict.insert(
                "session-id".to_string(),
                zbus::zvariant::Value::from(sid),
            );
            return (("unix-session".to_string(), dict), "unix-session");
        }
    }
    let start_time = std::fs::read_to_string("/proc/self/stat")
        .ok()
        .and_then(|s| {
            let after = s.rsplit_once(')')?.1;
            // Fields after comm: state is field 3, so
            // starttime (field 22) is index 19 here.
            after.split_whitespace().nth(19)?.parse::<u64>().ok()
        })
        .unwrap_or(0);
    let mut dict = HashMap::new();
    dict.insert(
        "pid".to_string(),
        zbus::zvariant::Value::from(std::process::id()),
    );
    dict.insert(
        "start-time".to_string(),
        zbus::zvariant::Value::from(start_time),
    );
    (("unix-process".to_string(), dict), "unix-process")
}

/// D-Bus thread: serve the agent object on the system
/// bus, register with polkitd, report readiness, then
/// keep the connection alive for the process lifetime.
fn dbus_thread(tx: Sender<UiMsg>, ready_tx: Sender<Result<&'static str, String>>) {
    let built: Result<zbus::blocking::Connection, String> = (|| {
        zbus::blocking::connection::Builder::system()
            .map_err(|e| format!("no system bus: {e}"))?
            .serve_at(AGENT_PATH, AgentService { tx })
            .map_err(|e| format!("serve agent object: {e}"))?
            .build()
            .map_err(|e| format!("system bus connect: {e}"))
    })();
    let conn = match built {
        Ok(c) => c,
        Err(e) => {
            let _ = ready_tx.send(Err(e));
            return;
        }
    };
    let (subject, kind) = registration_subject();
    let locale = std::env::var("LC_ALL")
        .or_else(|_| std::env::var("LANG"))
        .unwrap_or_else(|_| "C".to_string());
    let registered: Result<(), String> = (|| {
        let authority = zbus::blocking::Proxy::new(
            &conn,
            "org.freedesktop.PolicyKit1",
            "/org/freedesktop/PolicyKit1/Authority",
            "org.freedesktop.PolicyKit1.Authority",
        )
        .map_err(|e| e.to_string())?;
        // polkit's RegisterAuthenticationAgent signature is
        // ((sa{sv})ss): the object path is a plain string,
        // not an object-path type (proven on the test VPS,
        // polkit 124: "Type of message, ((sa{sv})so), does
        // not match expected type ((sa{sv})ss)").
        authority
            .call::<_, _, ()>(
                "RegisterAuthenticationAgent",
                &(subject, locale, AGENT_PATH),
            )
            .map_err(|e| e.to_string())
    })();
    match registered {
        Ok(()) => {
            let _ = ready_tx.send(Ok(kind));
            // Keep the connection (and registration) alive.
            loop {
                std::thread::sleep(Duration::from_secs(3600));
            }
        }
        Err(e) => {
            let _ = ready_tx.send(Err(format!("register: {e}")));
        }
    }
}

// --- Sheet UI ----------------------------------------------------------------

struct Dialog {
    challenge: Challenge,
    win: Window,
    mg: i32,
    geom: SheetGeom,
    win_pos: (i32, i32),
    selected: usize,
    list_scroll: usize,
    entry: String,
    cursor: usize,
    echo_off: bool,
    prompt: String,
    helper_ready: bool,
    busy: bool,
    busy_dots: usize,
    error: String,
    info: String,
    caps_lock: bool,
    attempts: u32,
    spawns: u32,
    helper_gen: u64,
    helper_tx: Option<Sender<HelperCmd>>,
    shake_start: Option<Instant>,
    hits: markhor_appkit::Hits,
    hover: markhor_appkit::HoverTracker,
    prev: Option<cairo::ImageSurface>,
    dirty: bool,
}

struct App {
    conn: Conn,
    screen: usize,
    root: Window,
    visual: Visualid,
    colormap: Colormap,
    theme: LiveTheme,
    icons: markhor_render::IconCache,
    glyphs: markhor_render::GlyphCache,
    keymap: Option<markhor_appkit::Keymap>,
    queue: VecDeque<Challenge>,
    dialog: Option<Dialog>,
    helper_ev_tx: Sender<HelperEvent>,
    helper_ev_rx: Receiver<HelperEvent>,
    simulate: bool,
    simulate_outcome: Option<AuthOutcome>,
    avatar_cache: HashMap<String, Option<cairo::ImageSurface>>,
}

impl App {
    fn helper(&self) -> Option<String> {
        helper_path(self.simulate)
    }

    /// Open the sheet for the next queued challenge.
    fn open_next(&mut self) {
        if self.dialog.is_some() {
            return;
        }
        let Some(challenge) = self.queue.pop_front() else {
            return;
        };
        let m = self.theme.metrics.clone();
        let mon = markhor_x11::primary_monitor(&self.conn, self.screen);
        let (sw, sh) = (mon.w as u16, mon.h as u16);
        // Measure the message + buttons on a scratch ctx so
        // the geometry hugs the real wrapped text.
        let scratch = markhor_render::new_surface(4, 4);
        let sctx = cairo::Context::new(&scratch).unwrap();
        let sheet_w = m
            .auth_sheet_width
            .min(sw as i32 - 2 * m.spacing_xl)
            .max(2 * m.spacing_xl + m.form_field_min_width);
        let (msg_h, _, _) = markhor_render::wrapped_text_height(
            &sctx,
            (sheet_w - 2 * m.spacing_xl) as f64,
            &m.font_family,
            m.heading_font_size,
            markhor_render::Weight::Semibold,
            &challenge.message,
            0,
        );
        let cancel_w = markhor_appkit::button_width(&sctx, "Cancel", &m)
            .max(m.button_min_width);
        let auth_w = markhor_appkit::button_width(&sctx, "Authenticate", &m)
            .max(m.button_min_width);
        drop(sctx);
        let caption = challenge
            .identities
            .first()
            .map(|i| i.caption().is_some())
            .unwrap_or(false);
        let geom = sheet_geometry(
            &m,
            sw as i32,
            msg_h.ceil() as i32,
            challenge.identities.len(),
            caption,
            cancel_w,
            auth_w,
        );
        let mg = markhor_render::popup_margin_live(
            &m,
            markhor_x11::comp_off(&self.conn, self.root),
        );
        let (cx, cy, _, _) = markhor_x11::centered_rect(mon, geom.w, geom.h);
        let win_pos = (cx, cy);
        let win = markhor_x11::create_argb_window_bg(
            &self.conn,
            self.screen,
            self.root,
            (win_pos.0 - mg) as i16,
            (win_pos.1 - mg) as i16,
            (geom.w + 2 * mg) as u16,
            (geom.h + 2 * mg) as u16,
            self.visual,
            self.colormap,
            EventMask::BUTTON_PRESS
                | EventMask::BUTTON_RELEASE
                | EventMask::POINTER_MOTION
                | EventMask::KEY_PRESS
                | EventMask::EXPOSURE,
            true,
            if mg == 0 {
                0xff00_0000 | markhor_theme::Colors::pixel_of(&self.theme.theme.colors.background)
            } else {
                0
            },
        )
        .expect("auth sheet window");
        markhor_x11::set_str_property(
            &self.conn,
            win,
            AtomEnum::WM_NAME.into(),
            AtomEnum::STRING.into(),
            "Authentication Required",
        );
        let class = "markhor-polkit-agent\0markhor-polkit-agent\0";
        markhor_x11::set_str_property(
            &self.conn,
            win,
            AtomEnum::WM_CLASS.into(),
            AtomEnum::STRING.into(),
            class,
        );
        if mg == 0 {
            markhor_render::shape_window_rounded(
                &self.conn,
                win,
                0,
                0,
                geom.w,
                geom.h,
                m.popover_card_radius,
            );
        }
        let _ = self.conn.map_window(win);
        let _ = self.conn.flush();
        // Keyboard + pointer grab so password keystrokes
        // cannot leak to the app beneath. Failure is
        // logged, not fatal (another grab may be active).
        let grabbed_pointer = markhor_x11::grab_popup_pointer(&self.conn, win);
        let grabbed_keyboard = matches!(
            self.conn
                .grab_keyboard(
                    false,
                    win,
                    Time::CURRENT_TIME,
                    GrabMode::ASYNC,
                    GrabMode::ASYNC,
                )
                .map(|c| c.reply()),
            Ok(Ok(r)) if r.status == GrabStatus::SUCCESS
        );
        self.keymap = markhor_appkit::Keymap::load(&self.conn);
        let caps_lock = self
            .conn
            .query_pointer(self.root)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| u16::from(r.mask) & 2 != 0)
            .unwrap_or(false);
        println!(
            "AUTH_SHEET action={} identities={} user={} grab_pointer={} grab_keyboard={}",
            challenge.action_id,
            challenge.identities.len(),
            challenge
                .identities
                .first()
                .map(|i| i.username.as_str())
                .unwrap_or(""),
            grabbed_pointer,
            grabbed_keyboard
        );
        markhor_core::log(
            "markhor-polkit-agent",
            &format!(
                "AUTH_SHEET action={} identities={}",
                challenge.action_id,
                challenge.identities.len()
            ),
        );
        // Geometry for proof clicks (sheet-relative centres,
        // the SETTINGS_*_GEOM pattern).
        println!(
            "AUTH_SHEET_GEOM w={} h={} field_xy={},{} cancel_xy={},{} auth_xy={},{} identity_y={} row_h={}",
            geom.w,
            geom.h,
            geom.field.0 + geom.field.2 / 2,
            geom.field.1 + geom.field.3 / 2,
            geom.cancel_btn.0 + geom.cancel_btn.2 / 2,
            geom.cancel_btn.1 + geom.cancel_btn.3 / 2,
            geom.auth_btn.0 + geom.auth_btn.2 / 2,
            geom.auth_btn.1 + geom.auth_btn.3 / 2,
            geom.identity_block.1,
            m.comfortable_row_height,
        );
        let mut hover = markhor_appkit::HoverTracker::new();
        hover.focused = Some("field".to_string());
        self.dialog = Some(Dialog {
            challenge,
            win,
            mg,
            geom,
            win_pos,
            selected: 0,
            list_scroll: 0,
            entry: String::new(),
            cursor: 0,
            echo_off: true,
            prompt: String::new(),
            helper_ready: false,
            busy: false,
            busy_dots: 0,
            error: String::new(),
            info: String::new(),
            caps_lock,
            attempts: 0,
            spawns: 0,
            helper_gen: 0,
            helper_tx: None,
            shake_start: None,
            hits: markhor_appkit::Hits::default(),
            hover,
            prev: None,
            dirty: true,
        });
        self.start_helper();
        self.draw();
    }

    /// (Re)spawn the helper for the selected identity.
    fn start_helper(&mut self) {
        let Some(path) = self.helper() else {
            if let Some(d) = &mut self.dialog {
                d.error =
                    "Authentication helper is not installed".into();
                d.dirty = true;
            }
            markhor_core::log(
                "markhor-polkit-agent",
                "AUTH_HELPER_MISSING polkit-agent-helper-1 not found",
            );
            return;
        };
        let ev_tx = self.helper_ev_tx.clone();
        let Some(d) = &mut self.dialog else { return };
        if d.spawns >= MAX_HELPER_SPAWNS {
            self.finish(AuthOutcome::Failed);
            return;
        }
        d.spawns += 1;
        d.helper_gen += 1;
        d.helper_ready = false;
        let gen = d.helper_gen;
        let username = d.challenge.identities[d.selected]
            .username
            .clone();
        let cookie = d.challenge.cookie.clone();
        d.helper_tx = Some(spawn_helper(gen, username, cookie, path, ev_tx));
    }

    fn abort_helper(&mut self) {
        if let Some(d) = &mut self.dialog {
            if let Some(tx) = d.helper_tx.take() {
                let _ = tx.send(HelperCmd::Abort);
            }
            d.helper_gen += 1; // stale events are dropped
        }
    }

    /// Resolve the current challenge and close the sheet.
    fn finish(&mut self, outcome: AuthOutcome) {
        self.abort_helper();
        if let Some(mut d) = self.dialog.take() {
            zeroize(&mut d.entry);
            zeroize(&mut d.challenge.cookie);
            println!(
                "AUTH_RESULT action={} result={} attempts={}",
                d.challenge.action_id,
                outcome.as_str(),
                d.attempts
            );
            markhor_core::log(
                "markhor-polkit-agent",
                &format!(
                    "AUTH_RESULT action={} result={} attempts={}",
                    d.challenge.action_id,
                    outcome.as_str(),
                    d.attempts
                ),
            );
            let _ = d.challenge.reply.send(outcome);
            markhor_x11::ungrab_popup_pointer(&self.conn);
            let _ = self.conn.ungrab_keyboard(Time::CURRENT_TIME);
            let _ = self.conn.destroy_window(d.win);
            markhor_render::forget_shaped_cache(d.win);
            let _ = self.conn.flush();
            if self.simulate {
                self.simulate_outcome = Some(outcome);
            }
        }
        self.open_next();
    }

    fn submit(&mut self) {
        let Some(d) = &mut self.dialog else { return };
        if d.busy || !d.helper_ready || d.entry.is_empty() {
            return;
        }
        let secret = std::mem::take(&mut d.entry);
        d.busy_dots = secret.chars().count();
        d.cursor = 0;
        d.busy = true;
        d.error.clear();
        d.info.clear();
        d.dirty = true;
        if let Some(tx) = &d.helper_tx {
            if tx.send(HelperCmd::Submit(secret)).is_err() {
                // Helper thread gone; its Died event (or the
                // spawn cap) resolves the sheet.
                d.busy = false;
                d.busy_dots = 0;
            }
        }
        self.draw();
    }

    fn select_identity(&mut self, idx: usize) {
        let Some(d) = &mut self.dialog else { return };
        if idx >= d.challenge.identities.len() || idx == d.selected || d.busy {
            return;
        }
        d.selected = idx;
        zeroize(&mut d.entry);
        d.cursor = 0;
        d.error.clear();
        d.info.clear();
        d.dirty = true;
        // Keep the selection inside the visible rows.
        let rows = d.geom.identity_rows_visible;
        if idx < d.list_scroll {
            d.list_scroll = idx;
        } else if idx >= d.list_scroll + rows {
            d.list_scroll = idx + 1 - rows;
        }
        self.abort_helper();
        self.start_helper();
        self.draw();
    }

    fn on_helper_event(&mut self, ev: HelperEvent) {
        let Some(d) = &self.dialog else { return };
        if ev.gen() != d.helper_gen {
            return; // stale helper (identity switch / cancel)
        }
        match ev {
            HelperEvent::Prompt { echo_off, prompt, .. } => {
                let d = self.dialog.as_mut().unwrap();
                d.echo_off = echo_off;
                d.prompt = prompt;
                d.helper_ready = true;
                d.busy = false;
                d.busy_dots = 0;
                d.dirty = true;
            }
            HelperEvent::Info { text, .. } => {
                let d = self.dialog.as_mut().unwrap();
                d.info = text;
                d.dirty = true;
            }
            HelperEvent::ErrorMsg { text, .. } => {
                let d = self.dialog.as_mut().unwrap();
                d.error = text;
                d.dirty = true;
            }
            HelperEvent::Success { .. } => {
                self.finish(AuthOutcome::Success);
                return;
            }
            HelperEvent::Failure { .. } => {
                let d = self.dialog.as_mut().unwrap();
                d.attempts += 1;
                d.busy = false;
                d.busy_dots = 0;
                zeroize(&mut d.entry);
                d.cursor = 0;
                if d.attempts >= MAX_ATTEMPTS {
                    self.finish(AuthOutcome::Failed);
                    return;
                }
                d.error = "Incorrect password".into();
                if !self.theme.metrics.reduce_motion {
                    d.shake_start = Some(Instant::now());
                }
                d.dirty = true;
                // Retry: fresh helper, same cookie.
                self.abort_helper();
                self.start_helper();
            }
            HelperEvent::Died { why, .. } => {
                markhor_core::log(
                    "markhor-polkit-agent",
                    &format!("AUTH_HELPER_DIED {why}"),
                );
                let d = self.dialog.as_mut().unwrap();
                d.busy = false;
                d.busy_dots = 0;
                d.helper_ready = false;
                if d.error.is_empty() {
                    d.error =
                        "Authentication helper stopped — try again".into();
                }
                d.dirty = true;
                self.abort_helper();
                self.start_helper();
            }
        }
        self.draw();
    }

    fn on_ui_msg(&mut self, msg: UiMsg) {
        match msg {
            UiMsg::Begin(challenge) => {
                self.queue.push_back(*challenge);
                self.open_next();
            }
            UiMsg::Cancel(cookie) => {
                // Queued challenge: drop it unresolved-sheet.
                if let Some(pos) =
                    self.queue.iter().position(|c| c.cookie == cookie)
                {
                    let mut ch = self.queue.remove(pos).unwrap();
                    zeroize(&mut ch.cookie);
                    let _ = ch.reply.send(AuthOutcome::Cancelled);
                    return;
                }
                let current = self
                    .dialog
                    .as_ref()
                    .map(|d| d.challenge.cookie == cookie)
                    .unwrap_or(false);
                if current {
                    self.finish(AuthOutcome::Cancelled);
                }
            }
        }
    }

    // --- Painting ------------------------------------------------------------

    fn avatar_surface(
        &mut self,
        identity: &Identity,
    ) -> Option<cairo::ImageSurface> {
        if let Some(cached) = self.avatar_cache.get(&identity.username) {
            return cached.clone();
        }
        let loaded = identity
            .avatar
            .as_ref()
            .and_then(|p| markhor_render::load_image_surface(p));
        self.avatar_cache
            .insert(identity.username.clone(), loaded.clone());
        loaded
    }

    fn draw_avatar(
        &mut self,
        ctx: &cairo::Context,
        identity: &Identity,
        cx: f64,
        cy: f64,
        d: f64,
        on_selection: bool,
    ) {
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        if let Some(img) = self.avatar_surface(identity) {
            ctx.save().unwrap();
            ctx.arc(cx, cy, d / 2.0, 0.0, std::f64::consts::TAU);
            ctx.clip();
            let iw = img.width() as f64;
            let ih = img.height() as f64;
            let scale = (d / iw).max(d / ih);
            ctx.translate(cx - iw * scale / 2.0, cy - ih * scale / 2.0);
            ctx.scale(scale, scale);
            let _ = ctx.set_source_surface(&img, 0.0, 0.0);
            let _ = ctx.paint();
            ctx.restore().unwrap();
            return;
        }
        // Initials disc (macOS account-picture fallback).
        // 2026-12-21: on the selection bubble the initial
        // is the pair ink and the disc shades AWAY from it
        // (black wash under white ink, white under black).
        // The old white-0.25 disc under a white initial
        // lightened the fill it sat on to ~3.1:1 even after
        // the bubble itself was deepened to 4.6:1.
        let (_, sel_ink) = t.colors.selection_pair();
        let sel_shade = if sel_ink.0 > 0.5 {
            markhor_theme::Rgba(0.0, 0.0, 0.0, 0.20)
        } else {
            markhor_theme::Rgba(1.0, 1.0, 1.0, 0.35)
        };
        ctx.arc(cx, cy, d / 2.0, 0.0, std::f64::consts::TAU);
        markhor_render::set(
            ctx,
            if on_selection {
                sel_shade
            } else {
                t.colors.c(&t.colors.accent).with_alpha(0.18)
            },
        );
        let _ = ctx.fill();
        let initial = identity.initial();
        let size = d * 0.42;
        let (tw, th) = markhor_render::text_size(
            ctx,
            &m.font_family,
            size,
            markhor_render::Weight::Semibold,
            &initial,
        );
        markhor_render::draw_text(
            ctx,
            cx - tw / 2.0,
            cy - th / 2.0,
            &m.font_family,
            size,
            markhor_render::Weight::Semibold,
            if on_selection {
                sel_ink
            } else {
                t.colors.c(&t.colors.accent)
            },
            &initial,
        );
    }

    fn draw(&mut self) {
        if self.dialog.is_none() {
            return;
        }
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        // Take the dialog out so painting can borrow the
        // icon/glyph/avatar caches mutably.
        let mut d = self.dialog.take().unwrap();
        let g = d.geom;
        let mg = d.mg;
        let surf = markhor_render::new_surface(g.w + 2 * mg, g.h + 2 * mg);
        let ctx = cairo::Context::new(&surf).unwrap();
        ctx.translate(mg as f64, mg as f64);
        if mg > 0 {
            markhor_render::draw_shadow(
                &ctx,
                &m,
                0.0,
                0.0,
                g.w as f64,
                g.h as f64,
                m.popover_card_radius,
            );
        }
        // Comp-off: opaque shaped card (no fade against a
        // painted backdrop — the stale-strip defect). The
        // card is the theme background so the surface-
        // coloured field/Cancel button read as controls
        // (surface-on-surface left Cancel as bare text).
        let card_alpha = if mg > 0 { t.colors.surface_alpha } else { 1.0 };
        markhor_render::fill_rounded(
            &ctx,
            0.0,
            0.0,
            g.w as f64,
            g.h as f64,
            m.popover_card_radius,
            t.colors.c(&t.colors.background).with_alpha(card_alpha),
        );
        markhor_render::stroke_rounded(
            &ctx,
            0.5,
            0.5,
            g.w as f64 - 1.0,
            g.h as f64 - 1.0,
            m.popover_card_radius,
            t.colors.c(&t.colors.border),
            1.0,
        );
        d.hits.clear();

        // Action icon, else the lock disc.
        let (ix, iy, id) = g.icon;
        let icon_name = d.challenge.icon_name.clone();
        let drew_icon = !icon_name.is_empty()
            && self.icons.lookup(&icon_name).is_some();
        if drew_icon {
            self.icons.draw_icon(
                &ctx,
                &icon_name,
                "",
                ix as f64,
                iy as f64,
                id as f64,
            );
        } else {
            ctx.arc(
                ix as f64 + id as f64 / 2.0,
                iy as f64 + id as f64 / 2.0,
                id as f64 / 2.0,
                0.0,
                std::f64::consts::TAU,
            );
            // 2026-12-21: lock disc is a filled pair
            // (hardcoded white glyph on the raw accent:
            // 3.65:1 dark blue, invisible on yellow).
            let (disc_fill, disc_ink) = t.colors.accent_pair();
            markhor_render::set(&ctx, disc_fill);
            let _ = ctx.fill();
            let gs = id as f64 * 0.52;
            let gx = ix as f64 + (id as f64 - gs) / 2.0;
            let gy = iy as f64 + (id as f64 - gs) / 2.0;
            if !self.glyphs.draw(
                &ctx,
                "lucide:lock",
                gx,
                gy,
                gs,
                disc_ink,
            ) {
                // Glyph rasteriser unavailable: draw the
                // lock with cairo so the sheet never blanks.
                markhor_render::set(
                    &ctx,
                    disc_ink,
                );
                ctx.set_line_width(gs * 0.09);
                ctx.arc(
                    gx + gs / 2.0,
                    gy + gs * 0.42,
                    gs * 0.26,
                    std::f64::consts::PI,
                    std::f64::consts::TAU,
                );
                let _ = ctx.stroke();
                markhor_render::fill_rounded(
                    &ctx,
                    gx + gs * 0.18,
                    gy + gs * 0.42,
                    gs * 0.64,
                    gs * 0.48,
                    gs * 0.08,
                    disc_ink,
                );
            }
        }

        // Friendly action message + action id caption.
        markhor_render::draw_text_multiline(
            &ctx,
            g.message.0 as f64,
            g.message.1 as f64,
            g.message.2 as f64,
            &m.font_family,
            m.heading_font_size,
            markhor_render::Weight::Semibold,
            t.colors.c(&t.colors.text),
            &d.challenge.message,
            0,
            true,
        );
        markhor_render::draw_text_box_vcenter(
            &ctx,
            g.action_caption.0 as f64,
            g.action_caption.1 as f64,
            g.action_caption.2 as f64,
            g.action_caption.3 as f64,
            &m.font_family,
            m.caption_font_size,
            markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary),
            &d.challenge.action_id,
            true,
        );

        // Identity block.
        let identities = d.challenge.identities.clone();
        if identities.len() <= 1 {
            if let Some(idn) = identities.first() {
                let ad = m.contacts_avatar_detail_size;
                let cx = g.w as f64 / 2.0;
                let cy = g.identity_block.1 as f64 + ad as f64 / 2.0;
                self.draw_avatar(&ctx, idn, cx, cy, ad as f64, false);
                let name_y = g.identity_block.1 + ad + m.spacing_sm;
                let name_h = (m.heading_font_size
                    * m.line_height_factor)
                    .ceil() as i32;
                markhor_render::draw_text_box_vcenter(
                    &ctx,
                    g.identity_block.0 as f64,
                    name_y as f64,
                    g.identity_block.2 as f64,
                    name_h as f64,
                    &m.font_family,
                    m.heading_font_size,
                    markhor_render::Weight::Semibold,
                    t.colors.c(&t.colors.text),
                    &idn.full_name,
                    true,
                );
                if let Some(caption) = idn.caption() {
                    markhor_render::draw_text_box_vcenter(
                        &ctx,
                        g.identity_block.0 as f64,
                        (name_y + name_h + m.spacing_xs) as f64,
                        g.identity_block.2 as f64,
                        g.action_caption.3 as f64,
                        &m.font_family,
                        m.caption_font_size,
                        markhor_render::Weight::Normal,
                        t.colors.c(&t.colors.text_secondary),
                        caption,
                        true,
                    );
                }
            }
        } else {
            // 2026-12-21: selected row is a filled pair
            // (raw selection + hardcoded white name/check).
            let (sel_fill, sel_ink) = t.colors.selection_pair();
            let rows = g.identity_rows_visible;
            for row in 0..rows {
                let idx = d.list_scroll + row;
                let Some(idn) = identities.get(idx) else { break };
                let ry = g.identity_block.1
                    + row as i32 * m.comfortable_row_height;
                let action = format!("identity:{idx}");
                if idx == d.selected {
                    markhor_render::fill_rounded(
                        &ctx,
                        g.identity_block.0 as f64,
                        ry as f64,
                        g.identity_block.2 as f64,
                        m.comfortable_row_height as f64,
                        m.selection_radius,
                        sel_fill,
                    );
                }
                if d.hover.focused.as_deref() == Some(action.as_str()) {
                    markhor_render::stroke_rounded(
                        &ctx,
                        g.identity_block.0 as f64,
                        ry as f64,
                        g.identity_block.2 as f64,
                        m.comfortable_row_height as f64,
                        m.selection_radius,
                        t.colors.c(&t.colors.accent),
                        m.focus_ring_width,
                    );
                }
                let ad = m.contacts_avatar_size;
                let acx = g.identity_block.0 as f64
                    + m.spacing_md as f64
                    + ad as f64 / 2.0;
                let acy =
                    ry as f64 + m.comfortable_row_height as f64 / 2.0;
                self.draw_avatar(&ctx, idn, acx, acy, ad as f64, idx == d.selected);
                let text_x = g.identity_block.0
                    + m.spacing_md
                    + ad
                    + m.spacing_md;
                let check_w = m.spacing_lg;
                let name_w = g.identity_block.0 + g.identity_block.2
                    - text_x
                    - check_w
                    - m.spacing_md;
                let label = match idn.caption() {
                    Some(c) => format!("{} ({})", idn.full_name, c),
                    None => idn.full_name.clone(),
                };
                markhor_render::draw_text_box_vcenter(
                    &ctx,
                    text_x as f64,
                    ry as f64,
                    name_w as f64,
                    m.comfortable_row_height as f64,
                    &m.font_family,
                    m.font_size,
                    markhor_render::Weight::Semibold,
                    if idx == d.selected {
                        sel_ink
                    } else {
                        t.colors.c(&t.colors.text)
                    },
                    &label,
                    false,
                );
                if idx == d.selected {
                    let gs = m.spacing_lg as f64 * 0.75;
                    let _ = self.glyphs.draw(
                        &ctx,
                        "lucide:check",
                        (g.identity_block.0 + g.identity_block.2
                            - m.spacing_md) as f64
                            - gs,
                        acy - gs / 2.0,
                        gs,
                        sel_ink,
                    );
                }
                d.hits.push(
                    g.identity_block.0,
                    ry,
                    g.identity_block.2,
                    m.comfortable_row_height,
                    &action,
                );
            }
        }

        // Password / response field (masked when echo off).
        let (display, display_cursor) = if d.busy {
            ("•".repeat(d.busy_dots), d.busy_dots * "•".len())
        } else if d.echo_off {
            let dots = d.entry.chars().count();
            let before = d.entry[..d.cursor.min(d.entry.len())]
                .chars()
                .count();
            ("•".repeat(dots), before * "•".len())
        } else {
            (d.entry.clone(), d.cursor)
        };
        let field_focused =
            d.hover.focused.as_deref() == Some("field");
        let mut field_state = d.hover.state(&d.hits, "field");
        field_state.disabled = d.busy || !d.helper_ready;
        field_state.focused = field_focused;
        markhor_appkit::text_field_state(
            &ctx,
            &mut d.hits,
            g.field.0,
            g.field.1,
            g.field.2,
            &display,
            display_cursor,
            field_focused,
            &clean_prompt(&d.prompt, d.echo_off),
            "field",
            field_state,
            &m,
            &t,
        );

        // Error / info / caps-lock line (always reserved).
        let (line_text, line_color) = if !d.error.is_empty() {
            (
                d.error.clone(),
                t.colors.c(&t.colors.traffic_close),
            )
        } else if !d.info.is_empty() {
            (
                d.info.clone(),
                t.colors.c(&t.colors.text_secondary),
            )
        } else if d.caps_lock && d.echo_off {
            (
                "Caps Lock is on".to_string(),
                t.colors.c(&t.colors.text_secondary),
            )
        } else {
            (String::new(), t.colors.c(&t.colors.text_secondary))
        };
        if !line_text.is_empty() {
            markhor_render::draw_text_box_vcenter(
                &ctx,
                g.error_line.0 as f64,
                g.error_line.1 as f64,
                g.error_line.2 as f64,
                g.error_line.3 as f64,
                &m.font_family,
                m.caption_font_size,
                markhor_render::Weight::Normal,
                line_color,
                &line_text,
                true,
            );
        }
        if d.caps_lock && d.echo_off && !d.error.is_empty() {
            // Both: error centred, caps hint right-aligned.
            let hint = "Caps Lock is on";
            let (hw, _) = markhor_render::text_size(
                &ctx,
                &m.font_family,
                m.caption_font_size,
                markhor_render::Weight::Normal,
                hint,
            );
            markhor_render::draw_text_box_vcenter(
                &ctx,
                (g.error_line.0 + g.error_line.2) as f64 - hw,
                g.error_line.1 as f64,
                hw,
                g.error_line.3 as f64,
                &m.font_family,
                m.caption_font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                hint,
                false,
            );
        }

        // Buttons.
        let cancel_state = d.hover.state(&d.hits, "cancel");
        markhor_appkit::button_state(
            &ctx,
            &mut d.hits,
            g.cancel_btn.0,
            g.cancel_btn.1,
            g.cancel_btn.2,
            "Cancel",
            false,
            "cancel",
            cancel_state,
            &m,
            &t,
        );
        let mut auth_state = d.hover.state(&d.hits, "auth");
        auth_state.disabled =
            d.busy || !d.helper_ready || d.entry.is_empty();
        markhor_appkit::button_state(
            &ctx,
            &mut d.hits,
            g.auth_btn.0,
            g.auth_btn.1,
            g.auth_btn.2,
            "Authenticate",
            true,
            "auth",
            auth_state,
            &m,
            &t,
        );

        drop(ctx);
        markhor_render::present_changed(
            &self.conn,
            d.win,
            surf,
            &mut d.prev,
            m.repaint_block_px,
        );
        let _ = self.conn.flush();
        d.dirty = false;
        self.dialog = Some(d);
    }

    // --- Input ---------------------------------------------------------------

    fn activate(&mut self, action: &str) {
        match action {
            "cancel" => self.finish(AuthOutcome::Cancelled),
            "auth" => self.submit(),
            "field" => {
                if let Some(d) = &mut self.dialog {
                    d.hover.focused = Some("field".into());
                    d.dirty = true;
                }
                self.draw();
            }
            other => {
                if let Some(idx) = other
                    .strip_prefix("identity:")
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    if let Some(d) = &mut self.dialog {
                        d.hover.focused = Some(other.to_string());
                    }
                    self.select_identity(idx);
                }
            }
        }
    }

    fn on_key(&mut self, detail: u8, state: u16) {
        let Some(d) = &mut self.dialog else { return };
        let caps = state & 2 != 0;
        if caps != d.caps_lock {
            d.caps_lock = caps;
            d.dirty = true;
        }
        // Tab / Enter / Space on a focused control.
        let hits = d.hits.clone();
        if let Some(fk) = d.hover.focus_key(&hits, detail, state) {
            match fk {
                markhor_appkit::FocusKey::Moved(_, _) => {
                    if let Some(d) = &mut self.dialog {
                        d.dirty = true;
                    }
                    self.draw();
                }
                markhor_appkit::FocusKey::Activate(action) => {
                    self.activate(&action);
                }
            }
            return;
        }
        // Decode via the server keymap (RDP truth), with
        // Unicode keysyms for non-ASCII password characters.
        let key = self.keymap.as_ref().and_then(|km| {
            let ks = km.keysym(detail, state);
            if ks >= 0x0100_0000 {
                char::from_u32(ks - 0x0100_0000)
                    .map(markhor_appkit::Key::Char)
            } else if (0xa0..=0xff).contains(&ks) {
                char::from_u32(ks).map(markhor_appkit::Key::Char)
            } else {
                km.decode(detail, state)
            }
        });
        let Some(key) = key else {
            if self.dialog.as_ref().map(|d| d.dirty).unwrap_or(false) {
                self.draw();
            }
            return;
        };
        match key {
            markhor_appkit::Key::Escape => {
                self.finish(AuthOutcome::Cancelled);
            }
            markhor_appkit::Key::Enter => {
                // Focused Cancel was handled by focus_key;
                // Enter anywhere else authenticates.
                self.submit();
            }
            markhor_appkit::Key::Up | markhor_appkit::Key::Down => {
                let (count, selected) = {
                    let d = self.dialog.as_ref().unwrap();
                    (d.challenge.identities.len(), d.selected)
                };
                if count > 1 {
                    let next = if key == markhor_appkit::Key::Up {
                        selected.saturating_sub(1)
                    } else {
                        (selected + 1).min(count - 1)
                    };
                    if let Some(d) = &mut self.dialog {
                        d.hover.focused =
                            Some(format!("identity:{next}"));
                    }
                    self.select_identity(next);
                }
            }
            _ => {
                let ctrl = state & 4 != 0;
                let d = self.dialog.as_mut().unwrap();
                if d.busy {
                    return;
                }
                // Typing always lands in the field.
                d.hover.focused = Some("field".into());
                match (&key, ctrl) {
                    (markhor_appkit::Key::Char('u'), true) => {
                        zeroize(&mut d.entry);
                        d.cursor = 0;
                    }
                    (markhor_appkit::Key::Char('a'), true) => {
                        d.cursor = 0;
                    }
                    (markhor_appkit::Key::Char('e'), true) => {
                        d.cursor = d.entry.len();
                    }
                    _ => {
                        markhor_appkit::edit_line(
                            &mut d.entry,
                            &mut d.cursor,
                            &key,
                        );
                    }
                }
                d.dirty = true;
                self.draw();
            }
        }
    }

    fn on_button(&mut self, detail: u8, x: i32, y: i32, press: bool) {
        let Some(d) = &mut self.dialog else { return };
        let (lx, ly) = (x - d.mg, y - d.mg);
        if press && (detail == 4 || detail == 5) {
            // Wheel over the identity picker.
            let g = d.geom;
            let in_list = lx >= g.identity_block.0
                && lx < g.identity_block.0 + g.identity_block.2
                && ly >= g.identity_block.1
                && ly < g.identity_block.1 + g.identity_block.3;
            let count = d.challenge.identities.len();
            if in_list && count > g.identity_rows_visible {
                let max_scroll = count - g.identity_rows_visible;
                let delta = markhor_appkit::wheel_delta(detail, 1.0, self.theme.metrics.scroll_factor());
                d.list_scroll = (d.list_scroll as i32 + delta).clamp(0, max_scroll as i32) as usize;
                d.dirty = true;
                self.draw();
            }
            return;
        }
        if detail != 1 {
            return;
        }
        if press {
            let hits = d.hits.clone();
            if d.hover.on_press(&hits, lx, ly) {
                d.dirty = true;
                self.draw();
            }
        } else {
            let hits = d.hits.clone();
            let action = d.hover.on_release(&hits, lx, ly);
            match action {
                Some(a) => self.activate(&a),
                None => {
                    if let Some(d) = &mut self.dialog {
                        d.dirty = true;
                    }
                    self.draw();
                }
            }
        }
    }

    fn run(
        &mut self,
        ui_rx: Receiver<UiMsg>,
    ) -> Option<AuthOutcome> {
        let mut last_blink = Instant::now();
        loop {
            while let Ok(msg) = ui_rx.try_recv() {
                self.on_ui_msg(msg);
            }
            while let Ok(ev) = self.helper_ev_rx.try_recv() {
                self.on_helper_event(ev);
            }
            if self.simulate && self.simulate_outcome.is_some() {
                return self.simulate_outcome;
            }
            if self.theme.poll() {
                self.icons
                    .set_theme(&self.theme.theme.icon_theme.clone());
                if let Some(d) = &mut self.dialog {
                    d.prev = None;
                    d.dirty = true;
                }
            }
            // Shake animation: move the whole sheet.
            let shaking = self
                .dialog
                .as_ref()
                .map(|d| d.shake_start.is_some())
                .unwrap_or(false);
            if shaking {
                let m = self.theme.metrics.clone();
                let d = self.dialog.as_mut().unwrap();
                let elapsed =
                    d.shake_start.unwrap().elapsed().as_millis() as u64;
                let off = shake_offset(
                    elapsed,
                    SHAKE_MS,
                    m.spacing_md,
                    m.reduce_motion,
                );
                let _ = self.conn.configure_window(
                    d.win,
                    &ConfigureWindowAux::new()
                        .x(d.win_pos.0 - d.mg + off)
                        .y(d.win_pos.1 - d.mg),
                );
                let _ = self.conn.flush();
                if elapsed >= SHAKE_MS {
                    d.shake_start = None;
                }
            }
            // Caret blink redraw.
            if self.dialog.is_some()
                && last_blink.elapsed()
                    >= Duration::from_millis(
                        self.theme.metrics.caret_blink_ms.max(100),
                    )
            {
                last_blink = Instant::now();
                if let Some(d) = &mut self.dialog {
                    d.dirty = true;
                }
            }
            if self
                .dialog
                .as_ref()
                .map(|d| d.dirty)
                .unwrap_or(false)
            {
                self.draw();
            }
            match self.conn.poll_for_event() {
                Ok(Some(event)) => match event {
                    Event::Expose(e) => {
                        if e.count == 0 {
                            if let Some(d) = &mut self.dialog {
                                if e.window == d.win {
                                    d.prev = None;
                                    d.dirty = true;
                                }
                            }
                        }
                    }
                    Event::KeyPress(e) => {
                        self.on_key(e.detail, u16::from(e.state));
                    }
                    Event::ButtonPress(e) => {
                        self.on_button(
                            e.detail,
                            e.event_x as i32,
                            e.event_y as i32,
                            true,
                        );
                    }
                    Event::ButtonRelease(e) => {
                        self.on_button(
                            e.detail,
                            e.event_x as i32,
                            e.event_y as i32,
                            false,
                        );
                    }
                    Event::MotionNotify(e) => {
                        if let Some(d) = &mut self.dialog {
                            let hits = d.hits.clone();
                            if d.hover.on_motion(
                                &hits,
                                e.event_x as i32 - d.mg,
                                e.event_y as i32 - d.mg,
                            ) {
                                d.dirty = true;
                            }
                        }
                    }
                    _ => {}
                },
                Ok(None) => {
                    let frame = if shaking {
                        self.theme.metrics.frame_interval_ms(
                            self.theme.metrics.reduced_performance(
                                markhor_x11::comp_off(&self.conn, self.root),
                            ),
                        )
                    } else {
                        30
                    };
                    std::thread::sleep(Duration::from_millis(frame));
                }
                Err(e) => {
                    // Display lost (logout / xrdp teardown):
                    // exit promptly, never orphan-spin.
                    markhor_core::log(
                        "markhor-polkit-agent",
                        &format!("display connection lost ({e}); exiting"),
                    );
                    std::process::exit(1);
                }
            }
        }
    }
}

// --- Entry point -------------------------------------------------------------

struct SimulateArgs {
    action_id: String,
    message: String,
    icon_name: String,
    identities: Vec<Identity>,
}

fn parse_simulate(args: &[String]) -> Option<SimulateArgs> {
    if !args.iter().any(|a| a == "--simulate") {
        return None;
    }
    let get = |name: &str| -> Option<String> {
        args.windows(2)
            .find(|w| w[0] == name)
            .map(|w| w[1].clone())
    };
    let identities = get("--simulate-identities")
        .unwrap_or_else(|| "ubuntu:Ubuntu".into())
        .split(',')
        .filter(|s| !s.trim().is_empty())
        .map(|pair| {
            let (user, full) = match pair.split_once(':') {
                Some((u, f)) => (u.trim(), f.trim()),
                None => (pair.trim(), pair.trim()),
            };
            Identity {
                username: user.to_string(),
                full_name: full.to_string(),
                home: std::path::PathBuf::from(format!("/home/{user}")),
                avatar: None,
            }
        })
        .collect();
    Some(SimulateArgs {
        action_id: get("--simulate-action")
            .unwrap_or_else(|| "org.freedesktop.timedate1.set-ntp".into()),
        message: get("--simulate-message").unwrap_or_else(|| {
            "Authentication is required to control whether \
             network time synchronization shall be enabled."
                .into()
        }),
        icon_name: get("--simulate-icon").unwrap_or_default(),
        identities,
    })
}

fn main() {
    markhor_render::spawn_heap_trim();
    let args: Vec<String> = std::env::args().collect();
    let simulate = parse_simulate(&args);
    let (conn, screen) = match markhor_x11::connect() {
        Ok(v) => v,
        Err(e) => {
            markhor_core::log(
                "markhor-polkit-agent",
                &format!("connect failed: {e}"),
            );
            println!("POLKIT_AGENT_REGISTER_FAILED no display: {e}");
            std::process::exit(2);
        }
    };
    let root = markhor_x11::root(&conn, screen);
    let (visual, colormap) =
        markhor_x11::argb_visual(&conn, screen).expect("ARGB visual");
    let theme = LiveTheme::new();
    let (ui_tx, ui_rx) = std::sync::mpsc::channel::<UiMsg>();
    let (helper_ev_tx, helper_ev_rx) =
        std::sync::mpsc::channel::<HelperEvent>();
    let mut app = App {
        conn,
        screen,
        root,
        visual,
        colormap,
        icons: markhor_render::IconCache::new(&theme.theme.icon_theme.clone()),
        glyphs: markhor_render::GlyphCache::new(),
        theme,
        keymap: None,
        queue: VecDeque::new(),
        dialog: None,
        helper_ev_tx,
        helper_ev_rx,
        simulate: simulate.is_some(),
        simulate_outcome: None,
        avatar_cache: HashMap::new(),
    };

    if let Some(sim) = simulate {
        // Proof harness: fabricated challenge, fake helper,
        // no D-Bus registration, no real authentication.
        let (reply_tx, _reply_rx) = std::sync::mpsc::channel();
        app.queue.push_back(Challenge {
            action_id: sim.action_id,
            message: sim.message,
            icon_name: sim.icon_name,
            cookie: "simulate-cookie".into(),
            identities: sim.identities,
            reply: reply_tx,
        });
        println!("POLKIT_AGENT_SIMULATE ready");
        app.open_next();
        let outcome = app.run(ui_rx);
        println!(
            "SIMULATE_RESULT {}",
            outcome.map(|o| o.as_str()).unwrap_or("none")
        );
        std::process::exit(match outcome {
            Some(AuthOutcome::Success) => 0,
            Some(AuthOutcome::Cancelled) => 3,
            _ => 4,
        });
    }

    if helper_path(false).is_none() {
        println!(
            "POLKIT_AGENT_REGISTER_FAILED polkit-agent-helper-1 not installed"
        );
        markhor_core::log(
            "markhor-polkit-agent",
            "POLKIT_AGENT_REGISTER_FAILED helper not installed",
        );
        std::process::exit(2);
    }
    let (ready_tx, ready_rx) =
        std::sync::mpsc::channel::<Result<&'static str, String>>();
    std::thread::spawn(move || dbus_thread(ui_tx, ready_tx));
    match ready_rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(kind)) => {
            println!("POLKIT_AGENT_READY subject={kind}");
            markhor_core::log(
                "markhor-polkit-agent",
                &format!("POLKIT_AGENT_READY subject={kind}"),
            );
        }
        Ok(Err(e)) => {
            println!("POLKIT_AGENT_REGISTER_FAILED {e}");
            markhor_core::log(
                "markhor-polkit-agent",
                &format!("POLKIT_AGENT_REGISTER_FAILED {e}"),
            );
            std::process::exit(2);
        }
        Err(_) => {
            println!(
                "POLKIT_AGENT_REGISTER_FAILED registration timed out"
            );
            markhor_core::log(
                "markhor-polkit-agent",
                "POLKIT_AGENT_REGISTER_FAILED registration timed out",
            );
            std::process::exit(2);
        }
    }
    app.run(ui_rx);
}
