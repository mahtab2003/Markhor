// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-portal (v0.0.233, owner round 2 slice 10, audit
//! E2.2/E2e): the xdg-desktop-portal backend + session
//! agents that replace the foreign GTK surfaces.
//!
//! Daemon mode (no args, started by markhor-session and by
//! D-Bus activation): owns
//! org.freedesktop.impl.portal.desktop.markhor on the
//! session bus — FileChooser (OpenFile/SaveFile/SaveFiles
//! hosting the v229 mac-style open panel), Settings
//! (org.freedesktop.appearance colour-scheme/accent from
//! Markhor tokens), Screenshot (markhor-screenshot --full) and
//! Print (the markhor-appkit CUPS print sheet). On the system
//! bus it registers as NetworkManager SecretAgent and
//! BlueZ pairing agent (default), both prompting with
//! mac-style sheets. Registration failures (no NM/BlueZ)
//! are logged, never fatal.
//!
//! Honest limits: GTK3 apps using GtkFileChooser directly
//! cannot be intercepted — they get the token GTK theme
//! only. Portal Request Close is not served (cancel in
//! the sheet itself). ScreenCast is not implemented.
//!
//! Sheet modes (spawned by the daemon, also proof entry
//! points): --open-panel/--save-panel/--alert/--colour/
//! --print-sheet/--password/--confirm. Each prints one
//! SHEET_RESULT line on stdout; a password travels only
//! through that pipe to the parent, never logged.

use std::collections::HashMap;
use std::io::Read as _;
use std::path::PathBuf;

use markhor_appkit::{
    AlertButton, AlertSheet, ColourPanel, Hits, Key, OpenPanel, PanelKind,
    PanelOutcome, PanelSpec, PrintSheet, SheetOutcome,
};
use markhor_theme::LiveTheme;
use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

fn ov<T>(v: T) -> OwnedValue
where Value<'static>: From<T> {
    OwnedValue::try_from(Value::from(v)).expect("owned value")
}

// ---- Sheet host window -----------------------------------------------------

enum Host {
    Panel(OpenPanel),
    Alert(AlertSheet),
    Colour(ColourPanel),
    Print(PrintSheet),
    Password(PasswordSheet),
}

/// Mac-style password prompt (NM secret / BlueZ passkey):
/// title, body, masked field with Show toggle, Cancel /
/// Join. The secret is returned to the caller only.
struct PasswordSheet {
    title: String,
    body: String,
    confirm_label: String,
    value: String,
    cursor: usize,
    show: bool,
    numeric: bool,
    hits: Hits,
}

impl PasswordSheet {
    fn paint(&mut self, ctx: &cairo::Context, win_w: i32, win_h: i32,
             m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        let w = m.auth_sheet_width.max(360);
        let h = m.card_padding * 2
            + markhor_render::line_height(m, m.heading_font_size) as i32
            + m.spacing_sm
            + markhor_render::line_height(m, m.font_size) as i32 * 3
            + m.spacing_md + m.field_height + m.spacing_lg
            + m.button_height;
        let w = w.min((win_w - 32).max(240));
        let h = h.min((win_h - 32).max(180));
        let (cx, cy) = ((win_w - w) / 2, (win_h - h) / 2);
        markhor_render::set(ctx, t.colors.c(&t.colors.text).with_alpha(0.32));
        ctx.rectangle(0.0, 0.0, win_w as f64, win_h as f64);
        let _ = ctx.fill();
        markhor_render::fill_rounded(ctx, cx as f64, cy as f64, w as f64,
            h as f64, m.card_radius, t.colors.c(&t.colors.surface));
        markhor_render::stroke_rounded(ctx, cx as f64, cy as f64, w as f64,
            h as f64, m.card_radius, t.colors.c(&t.colors.border), 1.0);
        let x = cx + m.card_padding;
        let cw = w - 2 * m.card_padding;
        let mut y = cy + m.card_padding;
        markhor_render::draw_text_box(ctx, x as f64, y as f64, cw as f64,
            &m.font_family, m.heading_font_size, markhor_render::Weight::Bold,
            t.colors.c(&t.colors.text), &self.title.clone(), false);
        y += markhor_render::line_height(m, m.heading_font_size) as i32
            + m.spacing_xs;
        let bh = markhor_render::draw_text_multiline(ctx, x as f64, y as f64,
            cw as f64, &m.font_family, m.font_size,
            markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary),
            &self.body.clone(), 3, false);
        y += bh as i32 + m.spacing_md;
        self.hits = Hits::default();
        let shown = if self.show {
            self.value.clone()
        } else {
            "•".repeat(self.value.chars().count())
        };
        // Masked cursor: text_field slices by byte, the
        // bullet is 3 bytes — scale the char count.
        let shown_cursor = if self.show {
            self.cursor
        } else {
            self.value[..self.cursor.min(self.value.len())]
                .chars().count() * "•".len()
        };
        markhor_appkit::text_field(ctx, &mut self.hits, x, y, cw - 84,
            &shown, shown_cursor, true, "Password", "pw:field", m, t);
        markhor_appkit::button(ctx, &mut self.hits, x + cw - 76, y, 76,
            if self.show { "Hide" } else { "Show" }, false,
            "pw:show", m, t);
        let by = cy + h - m.card_padding - m.button_height;
        markhor_appkit::button(ctx, &mut self.hits,
            cx + w - m.card_padding - 196, by, 92, "Cancel", false,
            "pw:cancel", m, t);
        markhor_appkit::button(ctx, &mut self.hits,
            cx + w - m.card_padding - 92, by, 92,
            &self.confirm_label.clone(), true, "pw:join", m, t);
    }
    fn press(&mut self, x: i32, y: i32) -> SheetOutcome<String> {
        println!("PASSWORD_PRESS x={} y={} hit={:?}", x, y,
            self.hits.at(x, y));
        match self.hits.at(x, y).as_deref() {
            Some("pw:cancel") => SheetOutcome::Cancelled,
            Some("pw:join") => SheetOutcome::Done(self.value.clone()),
            Some("pw:show") => {
                self.show = !self.show;
                SheetOutcome::Pending
            }
            _ => SheetOutcome::Pending,
        }
    }
    fn key(&mut self, key: &Key) -> SheetOutcome<String> {
        match key {
            Key::Enter => SheetOutcome::Done(self.value.clone()),
            Key::Escape => SheetOutcome::Cancelled,
            _ => {
                // Numeric passkeys accept digits only.
                if self.numeric {
                    if let Key::Char(c) = key {
                        if !c.is_ascii_digit() {
                            return SheetOutcome::Pending;
                        }
                    }
                }
                markhor_appkit::edit_line(&mut self.value, &mut self.cursor, key);
                SheetOutcome::Pending
            }
        }
    }
}

/// Run one sheet in its own window; returns the outcome
/// string for SHEET_RESULT (None = cancelled).
fn run_host(mut host: Host, title: &str) -> Option<String> {
    // WM_DELETE cancels the sheet properly (SHEET_RESULT still prints).
    markhor_appkit::manual_close();
    let (conn, win, mut w, mut h) = markhor_appkit::open_window_sized(
        "markhor-portal", title, "MARKHOR_PORTAL_GEOMETRY", (200, 90, 860, 600), markhor_appkit::WindowSize::new(560, 400));
    let mut theme = LiveTheme::new();
    let draw = |host: &mut Host, theme: &LiveTheme, w: i32, h: i32| {
        let mut surf = markhor_render::new_surface(w, h);
        {
            let ctx = cairo::Context::new(&surf).expect("cairo");
            markhor_render::set(&ctx,
                theme.theme.colors.c(&theme.theme.colors.background));
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
            let (m, t) = (&theme.metrics, &theme.theme);
            match host {
                Host::Panel(p) => p.paint(&ctx, w, h, m, t),
                Host::Alert(a) => a.paint(&ctx, w, h, m, t),
                Host::Colour(c) => c.paint(&ctx, w, h, m, t),
                Host::Print(p) => p.paint(&ctx, w, h, m, t),
                Host::Password(p) => p.paint(&ctx, w, h, m, t),
            }
        }
        markhor_render::present(&conn, win, &mut surf, 0, 0);
        let _ = conn.flush();
    };
    match &host {
        Host::Panel(p) => println!("PORTAL_PANEL {}", p.log_line(w, h, &theme.metrics)),
        Host::Alert(a) => println!("PORTAL_SHEET {}", a.log_line()),
        Host::Colour(c) => println!("PORTAL_SHEET {}", c.log_line()),
        Host::Print(p) => println!("PORTAL_SHEET {}", p.log_line()),
        Host::Password(p) => println!("PORTAL_SHEET PASSWORD title={:?}", p.title),
    }
    draw(&mut host, &theme, w, h);
    loop {
        if theme.poll() {
            draw(&mut host, &theme, w, h);
        }
        let Some(event) = markhor_appkit::poll_event(&conn) else {
            if markhor_appkit::take_close_request().is_some() {
                println!("WM_DELETE_CLOSE app=portal-sheet cancelled=true");
                return None;
            }
            continue;
        };
        match event {
            Event::Expose(e) if e.window == win && e.count == 0 => {
                draw(&mut host, &theme, w, h);
            }
            Event::ConfigureNotify(e) if e.window == win => {
                w = e.width as i32;
                h = e.height as i32;
                draw(&mut host, &theme, w, h);
            }
            Event::ButtonPress(e) => {
                let (x, y) = (e.event_x as i32, e.event_y as i32);
                let m = theme.metrics.clone();
                let outcome: SheetOutcome<String> = match &mut host {
                    Host::Panel(p) => match p.press(x, y, e.detail, w, h, &m) {
                        Some(PanelOutcome::Chosen(path)) =>
                            SheetOutcome::Done(path.to_string_lossy().to_string()),
                        Some(PanelOutcome::Cancelled) => SheetOutcome::Cancelled,
                        None => SheetOutcome::Pending,
                    },
                    Host::Alert(a) => match a.press(x, y) {
                        SheetOutcome::Done(i) =>
                            SheetOutcome::Done(i.to_string()),
                        SheetOutcome::Cancelled => SheetOutcome::Cancelled,
                        SheetOutcome::Pending => SheetOutcome::Pending,
                    },
                    Host::Colour(c) => c.press(x, y),
                    Host::Print(p) => match p.press(x, y) {
                        SheetOutcome::Done(()) => match p.print() {
                            Ok(msg) => SheetOutcome::Done(msg),
                            Err(msg) => {
                                p.status = msg;
                                SheetOutcome::Pending
                            }
                        },
                        SheetOutcome::Cancelled => SheetOutcome::Cancelled,
                        SheetOutcome::Pending => SheetOutcome::Pending,
                    },
                    Host::Password(p) => p.press(x, y),
                };
                match outcome {
                    SheetOutcome::Done(v) => return Some(v),
                    SheetOutcome::Cancelled => return None,
                    SheetOutcome::Pending => draw(&mut host, &theme, w, h),
                }
            }
            Event::KeyPress(e) => {
                let Some(key) = markhor_appkit::decode_key(e.detail, u16::from(e.state))
                else { continue };
                let cmd = u16::from(e.state) & 0x40 != 0;
                let m = theme.metrics.clone();
                let outcome: SheetOutcome<String> = match &mut host {
                    Host::Panel(p) => match p.key(&key, cmd, w, h, &m) {
                        Some(PanelOutcome::Chosen(path)) =>
                            SheetOutcome::Done(path.to_string_lossy().to_string()),
                        Some(PanelOutcome::Cancelled) => SheetOutcome::Cancelled,
                        None => SheetOutcome::Pending,
                    },
                    Host::Alert(a) => match a.key(&key) {
                        SheetOutcome::Done(i) =>
                            SheetOutcome::Done(i.to_string()),
                        SheetOutcome::Cancelled => SheetOutcome::Cancelled,
                        SheetOutcome::Pending => SheetOutcome::Pending,
                    },
                    Host::Colour(c) => c.key(&key),
                    Host::Print(p) => match p.key(&key) {
                        SheetOutcome::Done(()) => match p.print() {
                            Ok(msg) => SheetOutcome::Done(msg),
                            Err(msg) => {
                                p.status = msg;
                                SheetOutcome::Pending
                            }
                        },
                        SheetOutcome::Cancelled => SheetOutcome::Cancelled,
                        SheetOutcome::Pending => SheetOutcome::Pending,
                    },
                    Host::Password(p) => p.key(&key),
                };
                match outcome {
                    SheetOutcome::Done(v) => return Some(v),
                    SheetOutcome::Cancelled => return None,
                    SheetOutcome::Pending => draw(&mut host, &theme, w, h),
                }
            }
            _ => {}
        }
    }
}

/// Spawn a sheet mode of this binary and collect its
/// SHEET_RESULT (None = cancelled / failed).
fn spawn_sheet(args: &[&str]) -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let out = std::process::Command::new(exe).args(args)
        .stdin(std::process::Stdio::null())
        .output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        if !line.starts_with("SHEET_RESULT") {
            markhor_core::log("markhor-portal", line);
        }
        if let Some(v) = line.strip_prefix("SHEET_RESULT ") {
            return Some(v.to_string());
        }
        if line == "SHEET_RESULT cancelled" {
            return None;
        }
    }
    None
}

fn sheet_mode(args: &[String]) -> bool {
    let get = |i: usize| args.get(i).cloned().unwrap_or_default();
    let result: Option<String> = match args.get(1).map(|s| s.as_str()) {
        Some("--open-panel") | Some("--save-panel") => {
            let save = args[1] == "--save-panel";
            let title = if get(2).is_empty() {
                if save { "Save" } else { "Open" }.to_string()
            } else { get(2) };
            let start = if get(3).is_empty() {
                markhor_portal::home_dir()
            } else { PathBuf::from(get(3)) };
            let mut spec = PanelSpec::open_file(&title, start);
            if save {
                spec.kind = PanelKind::SaveFile;
                spec.choose_label = "Save".into();
                spec.save_name = get(4);
            }
            if !get(5).is_empty() {
                spec.extensions = get(5).split(',')
                    .map(|s| s.trim().to_lowercase())
                    .filter(|s| !s.is_empty()).collect();
                spec.filter_label = "Filtered".into();
            }
            run_host(Host::Panel(OpenPanel::new(spec)), &title)
        }
        Some("--alert") => {
            let buttons: Vec<AlertButton> = get(4).split('|')
                .filter(|s| !s.is_empty())
                .map(|s| AlertButton {
                    label: s.trim_start_matches('!').to_string(),
                    destructive: s.starts_with('!'),
                }).collect();
            let n = buttons.len().max(1);
            let sheet = AlertSheet::new(&get(2), &get(3), buttons,
                n - 1, 0);
            run_host(Host::Alert(sheet), &get(2))
        }
        Some("--colour") => {
            let (t2, c3) = (get(2), get(3));
            let panel = ColourPanel::new(
                if t2.is_empty() { "Colour" } else { &t2 },
                if c3.is_empty() { "#0071e3" } else { &c3 });
            run_host(Host::Colour(panel), "Colour")
        }
        Some("--print-sheet") => {
            let sheet = PrintSheet::collect(PathBuf::from(get(2)));
            run_host(Host::Print(sheet), "Print")
        }
        Some("--password") => {
            let sheet = PasswordSheet {
                title: get(2), body: get(3),
                confirm_label: if get(4).is_empty() {
                    "Join".into()
                } else { get(4) },
                value: String::new(), cursor: 0, show: false,
                numeric: get(5) == "numeric", hits: Hits::default(),
            };
            run_host(Host::Password(sheet), &get(2))
        }
        Some("--confirm") => {
            let c4 = get(4);
            let sheet = AlertSheet::confirm(&get(2), &get(3),
                if c4.is_empty() { "Confirm" } else { &c4 },
                get(5) == "destructive");
            run_host(Host::Alert(sheet), &get(2))
                .map(|i| if i == "1" { "confirmed".into() } else { i })
        }
        _ => return false,
    };
    match result {
        Some(v) => println!("SHEET_RESULT {}", v),
        None => println!("SHEET_RESULT cancelled"),
    }
    true
}

// ---- Portal interfaces -----------------------------------------------------

type Options = HashMap<String, OwnedValue>;

fn opt_bool(opts: &Options, key: &str) -> bool {
    opts.get(key)
        .and_then(|v| bool::try_from(v.clone()).ok())
        .unwrap_or(false)
}
fn opt_string(opts: &Options, key: &str) -> String {
    opts.get(key)
        .and_then(|v| String::try_from(v.clone()).ok())
        .unwrap_or_default()
}
fn opt_bytes(opts: &Options, key: &str) -> Vec<u8> {
    opts.get(key)
        .and_then(|v| Vec::<u8>::try_from(v.clone()).ok())
        .unwrap_or_default()
}
fn opt_filters(opts: &Options) -> Vec<(String, Vec<(u32, String)>)> {
    opts.get("filters")
        .and_then(|v| {
            Vec::<(String, Vec<(u32, String)>)>::try_from(v.clone()).ok()
        })
        .unwrap_or_default()
}

fn results_uris(paths: &[String]) -> HashMap<String, OwnedValue> {
    let uris: Vec<String> = paths.iter()
        .map(|p| markhor_portal::path_to_uri(std::path::Path::new(p)))
        .collect();
    let mut out = HashMap::new();
    out.insert("uris".to_string(), ov(uris));
    out
}

struct Portal;

#[zbus::interface(name = "org.freedesktop.impl.portal.FileChooser")]
impl Portal {
    fn open_file(&self, _handle: OwnedObjectPath, _app_id: &str,
                 _parent: &str, title: &str, options: Options)
        -> (u32, HashMap<String, OwnedValue>)
    {
        let start = {
            let b = opt_bytes(&options, "current_folder");
            let s = String::from_utf8_lossy(&b)
                .trim_end_matches('\0').to_string();
            if s.is_empty() {
                markhor_portal::home_dir().to_string_lossy().to_string()
            } else { s }
        };
        let exts = markhor_portal::filter_extensions(&opt_filters(&options));
        let _multiple = opt_bool(&options, "multiple");
        let _directory = opt_bool(&options, "directory");
        markhor_core::log("markhor-portal", &format!(
            "PORTAL_OPEN_FILE title={:?} exts={:?}", title, exts));
        match spawn_sheet(&["--open-panel", title, &start, "",
                            &exts.join(",")]) {
            Some(path) => (0, results_uris(&[path])),
            None => (1, HashMap::new()),
        }
    }

    fn save_file(&self, _handle: OwnedObjectPath, _app_id: &str,
                 _parent: &str, title: &str, options: Options)
        -> (u32, HashMap<String, OwnedValue>)
    {
        let start = {
            let b = opt_bytes(&options, "current_folder");
            let s = String::from_utf8_lossy(&b)
                .trim_end_matches('\0').to_string();
            if s.is_empty() {
                markhor_portal::home_dir().to_string_lossy().to_string()
            } else { s }
        };
        let name = opt_string(&options, "current_name");
        let exts = markhor_portal::filter_extensions(&opt_filters(&options));
        match spawn_sheet(&["--save-panel", title, &start, &name,
                            &exts.join(",")]) {
            Some(path) => (0, results_uris(&[path])),
            None => (1, HashMap::new()),
        }
    }

    fn save_files(&self, _handle: OwnedObjectPath, _app_id: &str,
                  _parent: &str, title: &str, options: Options)
        -> (u32, HashMap<String, OwnedValue>)
    {
        let files: Vec<Vec<u8>> = options.get("files")
            .and_then(|v| Vec::<Vec<u8>>::try_from(v.clone()).ok())
            .unwrap_or_default();
        let names: Vec<String> = files.iter()
            .map(|b| String::from_utf8_lossy(b)
                .trim_end_matches('\0').to_string())
            .collect();
        match spawn_sheet(&["--open-panel", title,
                            &markhor_portal::home_dir().to_string_lossy(),
                            "", ""]) {
            Some(dir) => {
                let paths: Vec<String> = names.iter()
                    .map(|n| format!("{}/{}", dir.trim_end_matches('/'), n))
                    .collect();
                (0, results_uris(&paths))
            }
            None => (1, HashMap::new()),
        }
    }

    #[zbus(property)]
    fn version(&self) -> u32 { 4 }
}

struct PortalSettings;

fn appearance_values() -> HashMap<String, OwnedValue> {
    let theme = markhor_theme::Theme::load();
    let mut out = HashMap::new();
    out.insert("color-scheme".to_string(),
        ov(markhor_portal::color_scheme(&theme.mode)));
    let (r, g, b) = markhor_portal::accent_rgb(&theme.colors.accent);
    out.insert("accent-color".to_string(), ov((r, g, b)));
    out.insert("contrast".to_string(), ov(
        if theme.mode == "high-contrast" { 1u32 } else { 0u32 }));
    out
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Settings")]
impl PortalSettings {
    fn read(&self, namespace: &str, key: &str)
        -> Result<OwnedValue, zbus::fdo::Error>
    {
        if namespace == "org.freedesktop.appearance" {
            if let Some(v) = appearance_values().remove(key) {
                return Ok(v);
            }
        }
        Err(zbus::fdo::Error::Failed(format!(
            "unknown setting {}.{}", namespace, key)))
    }
    fn read_all(&self, namespaces: Vec<String>)
        -> HashMap<String, HashMap<String, OwnedValue>>
    {
        let mut out = HashMap::new();
        if namespaces.is_empty()
            || namespaces.iter().any(|n| n == "org.freedesktop.appearance")
        {
            out.insert("org.freedesktop.appearance".to_string(),
                appearance_values());
        }
        out
    }
    #[zbus(property)]
    fn version(&self) -> u32 { 2 }
    #[zbus(signal)]
    async fn setting_changed(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        namespace: &str, key: &str, value: Value<'_>,
    ) -> zbus::Result<()>;
}

struct PortalScreenshot;

#[zbus::interface(name = "org.freedesktop.impl.portal.Screenshot")]
impl PortalScreenshot {
    fn screenshot(&self, _handle: OwnedObjectPath, _app_id: &str,
                  _parent: &str, _options: Options)
        -> (u32, HashMap<String, OwnedValue>)
    {
        // Reuse markhor-screenshot's full-screen capture; the
        // file lands in the owner's screenshot folder.
        let exe = std::env::current_exe().ok()
            .and_then(|p| p.parent().map(|d| d.join("markhor-screenshot")))
            .filter(|p| p.exists())
            .unwrap_or_else(|| PathBuf::from("markhor-screenshot"));
        let out = std::process::Command::new(exe)
            .args(["--full", "--no-thumb"]).output();
        if let Ok(out) = out {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                if let Some(p) = line.strip_prefix("SCREENSHOT_SAVED ") {
                    let mut res = HashMap::new();
                    res.insert("uri".to_string(), ov(
                        markhor_portal::path_to_uri(
                            std::path::Path::new(p.trim()))));
                    return (0, res);
                }
            }
        }
        (2, HashMap::new())
    }
    #[zbus(property)]
    fn version(&self) -> u32 { 2 }
}

struct PortalPrint;

#[zbus::interface(name = "org.freedesktop.impl.portal.Print")]
impl PortalPrint {
    fn print(&self, _handle: OwnedObjectPath, _app_id: &str,
             _parent: &str, _title: &str,
             fd: zbus::zvariant::OwnedFd, _options: Options)
        -> (u32, HashMap<String, OwnedValue>)
    {
        use std::os::fd::AsFd as _;
        let mut file = std::fs::File::from(
            fd.as_fd().try_clone_to_owned()
                .unwrap_or_else(|_| {
                    std::fs::File::open("/dev/null").unwrap().into()
                }));
        let tmp = std::env::temp_dir()
            .join(format!("markhor-portal-print-{}.pdf", std::process::id()));
        let mut buf = Vec::new();
        if file.read_to_end(&mut buf).is_err()
            || std::fs::write(&tmp, &buf).is_err()
        {
            return (2, HashMap::new());
        }
        let r = spawn_sheet(&["--print-sheet",
            &tmp.to_string_lossy()]);
        let _ = std::fs::remove_file(&tmp);
        match r {
            Some(_) => (0, HashMap::new()),
            None => (1, HashMap::new()),
        }
    }
    #[zbus(property)]
    fn version(&self) -> u32 { 1 }
}

// ---- NM SecretAgent --------------------------------------------------------

struct NmAgent;

#[zbus::interface(name = "org.freedesktop.NetworkManager.SecretAgent")]
impl NmAgent {
    fn get_secrets(
        &self,
        connection: HashMap<String, HashMap<String, OwnedValue>>,
        _connection_path: OwnedObjectPath,
        setting_name: &str,
        hints: Vec<String>,
        flags: u32,
    ) -> Result<HashMap<String, HashMap<String, OwnedValue>>,
                zbus::fdo::Error>
    {
        // flags & 0x1 = allow interaction. Without it we
        // have no stored secrets (own keyring deferred —
        // owner decision), so fail honestly.
        if flags & 0x1 == 0 {
            return Err(zbus::fdo::Error::Failed(
                "no stored secret and interaction not allowed".into()));
        }
        let label = markhor_portal::nm_prompt_label(&connection, setting_name);
        let title = format!("Wi-Fi password for “{}”", label);
        let body = "Enter the password to join this network. \
            It is sent to NetworkManager only — Markhor does \
            not store or log it.";
        markhor_core::log("markhor-portal", &format!(
            "NM_SECRET_PROMPT setting={} label={:?}",
            setting_name, label));
        match spawn_sheet(&["--password", &title, body, "Join"]) {
            Some(secret) => {
                let key = markhor_portal::secret_key(setting_name, &hints);
                let mut inner = HashMap::new();
                inner.insert(key, ov(secret));
                let mut out = HashMap::new();
                out.insert(setting_name.to_string(), inner);
                Ok(out)
            }
            None => Err(zbus::fdo::Error::Failed(
                "user cancelled".into())),
        }
    }
    fn cancel_get_secrets(&self, _connection_path: OwnedObjectPath,
                          _setting_name: &str) {}
    fn save_secrets(
        &self,
        _connection: HashMap<String, HashMap<String, OwnedValue>>,
        _connection_path: OwnedObjectPath,
    ) {
        // No own secret store (deferred owner decision);
        // NM keeps its own storage policy. Never log.
    }
    fn delete_secrets(
        &self,
        _connection: HashMap<String, HashMap<String, OwnedValue>>,
        _connection_path: OwnedObjectPath,
    ) {}
}

// ---- BlueZ pairing agent ---------------------------------------------------

struct BluezAgent;

fn bluez_device_name(path: &str) -> String {
    // Best effort: org.bluez.Device1 Alias/Name on the
    // system bus; fall back to the object path tail.
    let fallback = path.rsplit('/').next().unwrap_or(path).to_string();
    let Ok(conn) = zbus::blocking::Connection::system() else {
        return fallback;
    };
    for prop in ["Alias", "Name"] {
        let r: Result<OwnedValue, _> = conn.call_method(
            Some("org.bluez"), path,
            Some("org.freedesktop.DBus.Properties"), "Get",
            &("org.bluez.Device1", prop))
            .and_then(|m| m.body().deserialize::<OwnedValue>());
        if let Ok(v) = r {
            if let Ok(s) = String::try_from(v) {
                if !s.is_empty() {
                    return s;
                }
            }
        }
    }
    fallback
}

fn confirm_pairing(title: &str, body: &str) -> Result<(), zbus::fdo::Error> {
    markhor_core::log("markhor-portal", &format!("BT_PAIR_PROMPT title={:?}", title));
    match spawn_sheet(&["--confirm", title, body, "Pair"]) {
        Some(v) if v == "confirmed" => Ok(()),
        _ => Err(zbus::fdo::Error::Failed("user rejected pairing".into())),
    }
}

#[zbus::interface(name = "org.bluez.Agent1")]
impl BluezAgent {
    fn release(&self) {}
    fn request_pin_code(&self, device: OwnedObjectPath)
        -> Result<String, zbus::fdo::Error>
    {
        let name = bluez_device_name(device.as_str());
        spawn_sheet(&["--password",
            &format!("Bluetooth PIN for “{}”", name),
            "Enter the PIN shown on the device.", "Pair", "numeric"])
            .ok_or_else(|| zbus::fdo::Error::Failed("cancelled".into()))
    }
    fn display_pin_code(&self, device: OwnedObjectPath, pincode: &str) {
        let name = bluez_device_name(device.as_str());
        let _ = spawn_sheet(&["--alert",
            &format!("Pair with “{}”", name),
            &format!("Enter this PIN on the device: {}", pincode),
            "Done"]);
    }
    fn request_passkey(&self, device: OwnedObjectPath)
        -> Result<u32, zbus::fdo::Error>
    {
        let name = bluez_device_name(device.as_str());
        let v = spawn_sheet(&["--password",
            &format!("Bluetooth passkey for “{}”", name),
            "Enter the passkey shown on the device.", "Pair", "numeric"])
            .ok_or_else(|| zbus::fdo::Error::Failed("cancelled".into()))?;
        v.trim().parse::<u32>()
            .map_err(|_| zbus::fdo::Error::Failed("bad passkey".into()))
    }
    fn display_passkey(&self, device: OwnedObjectPath, passkey: u32,
                       _entered: u16) {
        let name = bluez_device_name(device.as_str());
        let _ = spawn_sheet(&["--alert",
            &format!("Pair with “{}”", name),
            &format!("Enter this passkey on the device: {:06}", passkey),
            "Done"]);
    }
    fn request_confirmation(&self, device: OwnedObjectPath, passkey: u32)
        -> Result<(), zbus::fdo::Error>
    {
        let name = bluez_device_name(device.as_str());
        confirm_pairing(
            &format!("Pair with “{}”?", name),
            &format!("Confirm this code matches the one on the \
                device: {:06}", passkey))
    }
    fn request_authorization(&self, device: OwnedObjectPath)
        -> Result<(), zbus::fdo::Error>
    {
        let name = bluez_device_name(device.as_str());
        confirm_pairing(
            &format!("Pair with “{}”?", name),
            "This device wants to pair with this computer.")
    }
    fn authorize_service(&self, device: OwnedObjectPath, _uuid: &str)
        -> Result<(), zbus::fdo::Error>
    {
        let name = bluez_device_name(device.as_str());
        confirm_pairing(
            &format!("Allow “{}”?", name),
            "This device wants to use a Bluetooth service on \
             this computer.")
    }
    fn cancel(&self) {}
}

// ---- Daemon ----------------------------------------------------------------

fn register_agents(conn: &zbus::blocking::Connection, session_proof: bool) {
    // NM SecretAgent registration (system bus in real
    // life; session bus only under the proof env).
    let nm: Result<(), String> = conn.call_method(
        Some("org.freedesktop.NetworkManager"),
        "/org/freedesktop/NetworkManager/AgentManager",
        Some("org.freedesktop.NetworkManager.AgentManager"),
        "Register", &("markhor",))
        .map(|_| ()).map_err(|e| e.to_string());
    match nm {
        Ok(()) => {
            println!("PORTAL_AGENT nm=registered");
            markhor_core::log("markhor-portal", "PORTAL_AGENT nm=registered");
        }
        Err(e) => {
            println!("PORTAL_AGENT nm=unavailable ({})", e);
            markhor_core::log("markhor-portal",
                &format!("PORTAL_AGENT nm=unavailable {}", e));
        }
    }
    if session_proof {
        return;
    }
    let bt: Result<(), String> = (|| {
        conn.call_method(Some("org.bluez"), "/org/bluez",
            Some("org.bluez.AgentManager1"), "RegisterAgent",
            &(OwnedObjectPath::try_from("/org/markhor/bluez/agent")
                .map_err(|e| e.to_string())?, "KeyboardDisplay"))
            .map_err(|e| e.to_string())?;
        conn.call_method(Some("org.bluez"), "/org/bluez",
            Some("org.bluez.AgentManager1"), "RequestDefaultAgent",
            &(OwnedObjectPath::try_from("/org/markhor/bluez/agent")
                .map_err(|e| e.to_string())?,))
            .map_err(|e| e.to_string())?;
        Ok(())
    })();
    match bt {
        Ok(()) => {
            println!("PORTAL_AGENT bluez=registered-default");
            markhor_core::log("markhor-portal", "PORTAL_AGENT bluez=registered-default");
        }
        Err(e) => {
            println!("PORTAL_AGENT bluez=unavailable ({})", e);
            markhor_core::log("markhor-portal",
                &format!("PORTAL_AGENT bluez=unavailable {}", e));
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if sheet_mode(&args) {
        return;
    }
    // Proof fixture (disclosed): serve the agents on the
    // session bus so gdbus can drive them without a
    // system bus / NM / BlueZ. Real sessions use system.
    let session_proof =
        std::env::var("MARKHOR_PORTAL_AGENTS_SESSION").is_ok();

    // Session bus: portal backend. Under the proof
    // env the agents share this connection/name so
    // gdbus can reach their object paths.
    let mut builder = zbus::blocking::connection::Builder::session()
        .and_then(|b| b.name("org.freedesktop.impl.portal.desktop.markhor"))
        .and_then(|b| b.serve_at("/org/freedesktop/portal/desktop", Portal))
        .and_then(|b| b.serve_at("/org/freedesktop/portal/desktop", PortalSettings))
        .and_then(|b| b.serve_at("/org/freedesktop/portal/desktop", PortalScreenshot))
        .and_then(|b| b.serve_at("/org/freedesktop/portal/desktop", PortalPrint));
    if session_proof {
        builder = builder
            .and_then(|b| b.serve_at(
                "/org/freedesktop/NetworkManager/SecretAgent", NmAgent))
            .and_then(|b| b.serve_at("/org/markhor/bluez/agent", BluezAgent));
    }
    let portal_conn = builder.and_then(|b| b.build());
    match &portal_conn {
        Ok(_) => {
            println!("PORTAL_READY name=org.freedesktop.impl.portal.desktop.markhor interfaces=FileChooser,Settings,Screenshot,Print");
            markhor_core::log("markhor-portal", "PORTAL_READY");
        }
        Err(e) => {
            println!("PORTAL_FAIL {}", e);
            markhor_core::log("markhor-portal", &format!("PORTAL_FAIL {}", e));
            std::process::exit(1);
        }
    }

    // Agents bus: system (or session under proof env).
    let agents = if session_proof {
        // Already served on the portal connection;
        // registration calls go over it too.
        portal_conn.as_ref().map(|c| c.clone())
            .map_err(|e| zbus::Error::Failure(e.to_string()))
    } else {
        zbus::blocking::connection::Builder::system()
            .and_then(|b| b.serve_at(
                "/org/freedesktop/NetworkManager/SecretAgent", NmAgent))
            .and_then(|b| b.serve_at("/org/markhor/bluez/agent", BluezAgent))
            .and_then(|b| b.build())
    };
    match &agents {
        Ok(conn) => register_agents(conn, session_proof),
        Err(e) => {
            println!("PORTAL_AGENT bus=unavailable ({})", e);
            markhor_core::log("markhor-portal",
                &format!("PORTAL_AGENT bus=unavailable {}", e));
        }
    }

    // Settings SettingChanged on theme change.
    let portal_conn = portal_conn.unwrap();
    let mut last_mode = markhor_theme::Theme::load().mode;
    let mut last_accent = markhor_theme::Theme::load().colors.accent;
    loop {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let theme = markhor_theme::Theme::load();
        if theme.mode != last_mode || theme.colors.accent != last_accent {
            last_mode = theme.mode.clone();
            last_accent = theme.colors.accent.clone();
            for (key, value) in appearance_values() {
                let _ = portal_conn.emit_signal(
                    None::<&str>, "/org/freedesktop/portal/desktop",
                    "org.freedesktop.impl.portal.Settings",
                    "SettingChanged",
                    &("org.freedesktop.appearance", key.as_str(), value));
            }
            markhor_core::log("markhor-portal", "PORTAL_SETTINGS_CHANGED");
        }
        // Keep agents connection alive.
        let _ = &agents;
    }
}

