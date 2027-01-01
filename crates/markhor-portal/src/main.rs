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
    fn preferred_size(&self, m: &markhor_theme::Metrics) -> (i32, i32) {
        (m.auth_sheet_width.max(380), m.card_padding * 2
            + markhor_render::line_height(m, m.heading_font_size) as i32
            + m.spacing_sm
            + markhor_render::line_height(m, m.font_size) as i32 * 3
            + m.spacing_md + m.field_height + m.spacing_lg
            + m.button_height)
    }
    fn paint(&mut self, ctx: &cairo::Context, win_w: i32, win_h: i32,
             m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        // S12-010: standalone window IS the sheet.
        let (w, h, cx, cy) = (win_w, win_h, 0, 0);
        markhor_render::set(ctx, t.colors.c(&t.colors.surface));
        ctx.rectangle(0.0, 0.0, win_w as f64, win_h as f64);
        let _ = ctx.fill();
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
            markhor_appkit::password_mask(&self.value)
        };
        // Masked cursor: text_field slices by byte, the
        // bullet is 3 bytes — scale the char count.
        let shown_cursor = if self.show {
            self.cursor
        } else {
            self.value[..self.cursor.min(self.value.len())]
                .chars().count().min(markhor_appkit::PASSWORD_MASK_MAX) * "•".len()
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
                // R27: cap the secret field (held key).
                if self.value.chars().count() < 256
                    || matches!(key, Key::Backspace | Key::Delete) {
                    markhor_appkit::edit_line(&mut self.value, &mut self.cursor, key);
                }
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
    let mut theme = LiveTheme::new();
    // S12-007..010: window sized to the sheet, centred by
    // the WM fit, no 860x600 grey slab. Panels keep a real
    // browsing size; sheets are exact.
    match &mut host {
        Host::Panel(p) => p.standalone = true,
        Host::Alert(a) => a.standalone = true,
        Host::Colour(c) => c.standalone = true,
        Host::Print(p) => p.standalone = true,
        Host::Password(_) => {}
    }
    let (want_w, want_h) = {
        let m = &theme.metrics;
        let surf = markhor_render::new_surface(4, 4);
        let ctx = cairo::Context::new(&surf).expect("cairo");
        match &host {
            Host::Panel(_) => (860, 560),
            Host::Alert(a) => a.preferred_size(&ctx, m),
            Host::Colour(c) => c.preferred_size(m),
            Host::Print(p) => p.preferred_size(m),
            Host::Password(p) => p.preferred_size(m),
        }
    };
    markhor_appkit::explicit_geometry_next();
    markhor_appkit::dialog_next(); // S16-014: no Dock tile for a sheet
    let (conn, win, mut w, mut h) = markhor_appkit::open_window_sized(
        "markhor-portal", title, "MARKHOR_PORTAL_GEOMETRY",
        (200, 90, want_w, want_h),
        markhor_appkit::WindowSize::new(want_w.min(560), want_h.min(400)));
    println!("PORTAL_HOST size={}x{} title={:?}", w, h, title);
    let draw = |host: &mut Host, theme: &LiveTheme, w: i32, h: i32| {
        let mut surf = markhor_render::new_surface(w, h);
        {
            let ctx = cairo::Context::new(&surf).expect("cairo");
            markhor_render::set(&ctx,
                theme.theme.colors.c(&theme.theme.colors.background));
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
            let (m, t) = (&theme.metrics, &theme.theme);
            // Framed window over an opaque background fill:
            // solid card, same layout (r100fix1).
            markhor_appkit::sheets::set_standalone_comp_off(true);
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
                if let Host::Panel(p) = &mut host {
                    let st = u16::from(e.state);
                    p.set_modifiers(st & 4 != 0, st & 1 != 0);
                }
                let m = theme.metrics.clone();
                let outcome: SheetOutcome<String> = match &mut host {
                    Host::Panel(p) => match p.press(x, y, e.detail, w, h, &m) {
                        Some(PanelOutcome::Chosen(path)) =>
                            SheetOutcome::Done(serde_json::json!(
                                p.chosen_paths(&path).iter()
                                    .map(|q| q.to_string_lossy().to_string())
                                    .collect::<Vec<_>>()).to_string()),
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
                if let Host::Panel(p) = &mut host {
                    let st = u16::from(e.state);
                    p.set_modifiers(st & 4 != 0, st & 1 != 0);
                }
                let m = theme.metrics.clone();
                let outcome: SheetOutcome<String> = match &mut host {
                    Host::Panel(p) => match p.key(&key, cmd, w, h, &m) {
                        Some(PanelOutcome::Chosen(path)) =>
                            SheetOutcome::Done(serde_json::json!(
                                p.chosen_paths(&path).iter()
                                    .map(|q| q.to_string_lossy().to_string())
                                    .collect::<Vec<_>>()).to_string()),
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
    // R27: one sheet at a time. Concurrent portal calls
    // (two apps' file choosers, a pairing prompt over a
    // password sheet) stacked modal windows racing for
    // focus; later calls now queue behind the open sheet.
    static SHEET_LOCK: std::sync::OnceLock<std::sync::Mutex<()>> =
        std::sync::OnceLock::new();
    let _guard = SHEET_LOCK.get_or_init(|| std::sync::Mutex::new(()))
        .lock().unwrap_or_else(|e| e.into_inner());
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
            // arg 6: comma flags (multiple,directory,hidden)
            for flag in get(6).split(',') {
                match flag {
                    "multiple" => spec.multiple = true,
                    "hidden" => spec.show_hidden = true,
                    "directory" if !save => {
                        spec.kind = PanelKind::OpenFolder;
                        spec.choose_label = "Choose Folder".into();
                    }
                    _ => {}
                }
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

/// Panel SHEET_RESULT is a JSON path array (multiple);
/// a plain string still parses as one path.
/// R27: client titles go to argv + window title; bound.
fn cap_title(title: &str) -> String {
    let t: String = title.chars().take(256)
        .map(|c| if c.is_control() { ' ' } else { c }).collect();
    if t.trim().is_empty() { "Open".into() } else { t }
}

fn result_paths(v: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(v)
        .unwrap_or_else(|_| vec![v.to_string()])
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
        // S16-005: multiple/directory were read then ignored.
        let mut flags = Vec::new();
        if opt_bool(&options, "multiple") { flags.push("multiple"); }
        if opt_bool(&options, "directory") { flags.push("directory"); }
        markhor_core::log("markhor-portal", &format!(
            "PORTAL_OPEN_FILE title={:?} exts={:?} flags={:?}", title, exts, flags));
        match spawn_sheet(&["--open-panel", &cap_title(title), &start, "",
                            &exts.join(","), &flags.join(",")]) {
            Some(v) => (0, results_uris(&result_paths(&v))),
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
        match spawn_sheet(&["--save-panel", &cap_title(title), &start, &name,
                            &exts.join(",")]) {
            Some(v) => (0, results_uris(&result_paths(&v))),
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
        // Names only: a portal client must not be able to
        // smuggle ../ paths out of the chosen folder.
        let names: Vec<String> = files.iter()
            .filter_map(|b| {
                let raw = String::from_utf8_lossy(b)
                    .trim_end_matches('\0').to_string();
                std::path::Path::new(&raw).file_name()
                    .map(|n| n.to_string_lossy().to_string())
            })
            .filter(|n| !n.is_empty() && n != "." && n != "..")
            .collect();
        // R27: dedupe (duplicate names returned duplicate
        // URIs for one file) and cap the batch.
        let mut names = names;
        names.sort();
        names.dedup();
        names.truncate(256);
        if names.is_empty() {
            return (2, HashMap::new());
        }
        let start = {
            let b = opt_bytes(&options, "current_folder");
            let s = String::from_utf8_lossy(&b)
                .trim_end_matches('\0').to_string();
            if s.is_empty() {
                markhor_portal::home_dir().to_string_lossy().to_string()
            } else { s }
        };
        // S16-006: a FOLDER chooser (was a file open panel
        // whose chosen file was treated as a directory),
        // then one overwrite confirmation naming collisions.
        let Some(v) = spawn_sheet(&["--open-panel", &cap_title(title), &start,
                                    "", "", "directory"]) else {
            return (1, HashMap::new());
        };
        let Some(dir) = result_paths(&v).into_iter().next() else {
            return (1, HashMap::new());
        };
        let dir = PathBuf::from(dir);
        if !dir.is_dir() {
            return (2, HashMap::new());
        }
        let existing: Vec<&String> = names.iter()
            .filter(|n| dir.join(n).exists()).collect();
        if !existing.is_empty() {
            let body = format!(
                "{} already exist{} in this folder: {}. Replacing overwrites them.",
                existing.len(),
                if existing.len() == 1 { "s" } else { "" },
                existing.iter().map(|n| n.as_str())
                    .collect::<Vec<_>>().join(", "));
            match spawn_sheet(&["--confirm", "Replace existing files?",
                                &body, "Replace"]) {
                Some(v) if v == "confirmed" => {}
                _ => return (1, HashMap::new()),
            }
        }
        let paths: Vec<String> = names.iter()
            .map(|n| dir.join(n).to_string_lossy().to_string())
            .collect();
        (0, results_uris(&paths))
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
                  _parent: &str, options: Options)
        -> (u32, HashMap<String, OwnedValue>)
    {
        // R27: any portal client could screenshot silently
        // (interactive option ignored). Confirm unless the
        // client explicitly said interactive=false (the
        // frontend's own consent flow).
        let interactive = options.get("interactive")
            .and_then(|v| bool::try_from(v.clone()).ok())
            .unwrap_or(true);
        if interactive {
            match spawn_sheet(&["--confirm", "Share a screenshot?",
                "An application is asking for a picture of your screen.",
                "Share"]) {
                Some(v) if v == "confirmed" => {}
                _ => return (1, HashMap::new()),
            }
        }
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
        let file = std::fs::File::from(
            fd.as_fd().try_clone_to_owned()
                .unwrap_or_else(|_| {
                    std::fs::File::open("/dev/null").unwrap().into()
                }));
        // R27: was read_to_end (unbounded RAM from a
        // client fd) into a predictable /tmp name
        // (symlink-follow write). Stream with a cap into
        // the runtime dir, create_new, owner-only.
        let tmp = markhor_core::runtime_dir().join(format!(
            "portal-print-{}-{}.pdf", std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos()).unwrap_or(0)));
        let copied = (|| -> std::io::Result<u64> {
            use std::os::unix::fs::OpenOptionsExt as _;
            let mut out = std::fs::OpenOptions::new()
                .write(true).create_new(true).mode(0o600)
                .open(&tmp)?;
            let mut limited = file.take(256 * 1024 * 1024 + 1);
            std::io::copy(&mut limited, &mut out)
        })();
        match copied {
            Ok(n) if n <= 256 * 1024 * 1024 => {}
            _ => {
                let _ = std::fs::remove_file(&tmp);
                return (2, HashMap::new());
            }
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

