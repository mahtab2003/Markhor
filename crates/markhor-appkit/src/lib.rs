// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-appkit — shared scaffolding for the Markhor ecosystem apps
//! (v0.0.8): window creation in the shell's normal-window style,
//! keyboard decoding, civil-date math, JSON stores, desktop
//! notifications through the real org.freedesktop.Notifications
//! service (markhor-notify), and the shell's button/field drawing so
//! every app looks and behaves like the rest of the desktop.

use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;

pub use markhor_theme::{Metrics, Rgba, Theme};
pub type Conn = markhor_x11::Conn;

pub mod clipboard;
pub mod hw_async;
pub mod controls;
pub mod image_edit;
pub mod menu;
pub mod open_panel;
pub mod picker;
pub mod sheets;
pub mod xdnd;
pub use controls::{apply_cursor_name, caret_visible, monotonic_ms, ControlState, slide_window, Entrance, FocusKey, HitKind, HoverTracker};
pub use markhor_theme::MotionKind;
pub use clipboard::{Clipboard, TextEdit};
pub use open_panel::{OpenPanel, Outcome as PanelOutcome, PanelKind, PanelSpec};
pub use picker::{parse_hhmm, parse_iso_date, Picker, PickerOutcome};
pub use sheets::{AlertButton, AlertSheet, ColourPanel, PrintSheet, SheetOutcome};
pub use menu::{checked_label, menu_item_at, menu_label_extra_w, menu_reveal, menu_row_layout, menu_step, menu_type_ahead, menu_view, menu_wheel_delta, normalize_shortcut_label, ContextMenu, MenuItem, MenuView};

/// Build a shared context menu bound to this app's connection
/// (item I1): resolves the root window and the ARGB
/// visual/colormap the menu windows need.
pub fn context_menu(conn: &Conn, screen: usize) -> ContextMenu {
    let root = markhor_x11::root(conn, screen);
    let (visual, colormap) = markhor_x11::argb_visual(conn, screen).unwrap_or((0, 0));
    ContextMenu::new(screen, root, visual, colormap)
}

/// The (ContextMenu, Clipboard) pair for an appkit app on the
/// default screen — the standard item-I wiring.
pub fn menu_and_clipboard(conn: &Conn) -> (ContextMenu, Clipboard) {
    let root = markhor_x11::root(conn, 0);
    (context_menu(conn, 0), Clipboard::new(conn, 0, root).expect("clipboard helper window"))
}

/// R10: one wheel notch as a signed scroll delta honouring
/// the scroll-direction/speed tokens (Metrics::scroll_factor:
/// natural default flips the sign, traditional keeps it).
/// `base` is the surface's per-notch amount (rows or px).
/// A notch always moves at least one unit when scrolling is
/// enabled, so a slow scroll_speed cannot dead-zone a list.
/// Surfaces that hardcoded `detail == 5 { 3 } else { -3 }`
/// scrolled traditional-only while Files/Player/Settings
/// followed the token — the same gesture moved opposite
/// ways depending on the app.
pub fn wheel_delta(detail: u8, base: f64, scroll_factor: f64) -> i32 {
    let raw = match detail { 4 => -base, 5 => base, _ => return 0 };
    let d = (raw * scroll_factor).round() as i32;
    if d == 0 && scroll_factor != 0.0 && base != 0.0 {
        (raw * scroll_factor).signum() as i32
    } else { d }
}

// --- Windows ---------------------------------------------------------------

/// Per-app window size contract (2026-12-19 owner QEMU
/// test: Calculator opened huge with a tiny fixed keypad,
/// and no first-party app declared any size at all).
/// `min` is the smallest size the app's layout is
/// engineered for; `max` is set only where the content
/// genuinely stops growing (Calculator, Screenshot
/// chooser) — list/canvas apps leave it None so maximise
/// fills the work area. The WM owns saved-size restore;
/// these hints are what it clamps restore/resize against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowSize {
    pub min: (i32, i32),
    pub max: Option<(i32, i32)>,
}

impl WindowSize {
    pub const fn new(min_w: i32, min_h: i32) -> WindowSize {
        WindowSize { min: (min_w, min_h), max: None }
    }
    pub const fn capped(min_w: i32, min_h: i32, max_w: i32, max_h: i32) -> WindowSize {
        WindowSize { min: (min_w, min_h), max: Some((max_w, max_h)) }
    }
    /// Fallback for callers that do not declare a size: a
    /// bounded fraction of their own default.
    fn from_default(default: (i32, i32, i32, i32)) -> WindowSize {
        WindowSize {
            min: (
                ((default.2 as f64 * 0.55) as i32).clamp(360, 560).min(default.2),
                ((default.3 as f64 * 0.55) as i32).clamp(280, 420).min(default.3),
            ),
            max: None,
        }
    }
}

/// Publish ICCCM WM_NORMAL_HINTS (PMinSize, plus PMaxSize
/// when capped) for a window created outside
/// [`open_window_sized`] (Files, Settings, Screenshot,
/// Stickies) or when an app's contract changes at
/// runtime. Must run before mapping for the WM's first
/// framing read; a later call still updates other WMs.
pub fn set_size_hints(conn: &Conn, win: Window, size: WindowSize) {
    use x11rb::wrapper::ConnectionExt as _;
    let mut hints = [0u32; 18];
    hints[0] = 16; // PMinSize
    hints[5] = size.min.0.max(1) as u32;
    hints[6] = size.min.1.max(1) as u32;
    if let Some((max_w, max_h)) = size.max {
        hints[0] |= 32; // PMaxSize
        hints[7] = max_w.max(size.min.0).max(1) as u32;
        hints[8] = max_h.max(size.min.1).max(1) as u32;
    }
    let _ = conn.change_property32(PropMode::REPLACE, win, AtomEnum::WM_NORMAL_HINTS,
        AtomEnum::WM_SIZE_HINTS, &hints);
}

/// Fit a preferred default geometry inside the usable
/// screen: below the panel + titlebar, above the Dock
/// band, inside side margins. Defaults were authored on
/// 1280x800+ and several (Calendar 1120x660, every 980
/// list app at y=60..90) ran under the Dock or off the
/// edge on the owner's QEMU display, where the WM then
/// clamped the frame but the app had already laid out
/// for the larger size. Pure. A screen too small even
/// for the margins degrades to the screen itself.
pub fn fit_default_geometry(
    screen: (i32, i32),
    default: (i32, i32, i32, i32),
    top: i32,
    dock_reserve: i32,
    margin: i32,
) -> (i32, i32, i32, i32) {
    let (sw, sh) = (screen.0.max(1), screen.1.max(1));
    let margin = margin.max(0).min(sw / 4);
    let top = top.max(0).min(sh / 2);
    let dock = dock_reserve.max(0).min((sh - top) / 2);
    let w = default.2.min(sw - 2 * margin).max(1);
    let h = default.3.min(sh - top - dock).max(1);
    let x = default.0.clamp(margin, (sw - margin - w).max(margin));
    let y = default.1.clamp(top, (sh - dock - h).max(top));
    (x, y, w, h)
}

/// R5 edge-aware fit: `insets` = (left, right, top, bottom)
/// bands a default window must clear (panel on its edge +
/// titlebar, Dock on its edge). fit_default_geometry only
/// knew top-panel/bottom-Dock, so with the panel or Dock on
/// a side edge (owner items 26/28) new windows opened under
/// the bar and still wasted the bottom band at 1024x600.
/// Pure; degenerate insets degrade to the screen.
pub fn fit_in_workarea(
    screen: (i32, i32),
    default: (i32, i32, i32, i32),
    insets: (i32, i32, i32, i32),
    margin: i32,
) -> (i32, i32, i32, i32) {
    let (sw, sh) = (screen.0.max(1), screen.1.max(1));
    let margin = margin.max(0).min(sw / 4).min(sh / 4);
    let l = insets.0.max(0).min(sw / 2);
    let r = insets.1.max(0).min(sw / 2);
    let t = insets.2.max(0).min(sh / 2);
    let b = insets.3.max(0).min(sh / 2);
    let avail_w = (sw - l - r - 2 * margin).max(1);
    let avail_h = (sh - t - b - margin).max(1);
    let w = default.2.min(avail_w).max(1);
    let h = default.3.min(avail_h).max(1);
    let x = default.0.clamp(l + margin, (sw - r - margin - w).max(l + margin));
    let y = default.1.clamp(t, (sh - b - h).max(t));
    (x, y, w, h)
}

/// Default geometry clearing the panel and Dock on
/// WHICHEVER edges panel.toml/dock.toml put them (R5).
/// Autohidden bars reserve nothing; the Dock band is
/// cleared visually even in overlay mode, as before.
pub fn default_geometry(
    screen: (i32, i32),
    default: (i32, i32, i32, i32),
    m: &Metrics,
) -> (i32, i32, i32, i32) {
    let panel = markhor_core::read_toml_json(&markhor_core::config_file("panel.toml"));
    let panel_pos = panel.get("position").and_then(|v| v.as_str()).unwrap_or("top");
    let panel_hide = panel.get("autohide").and_then(|v| v.as_bool()).unwrap_or(false);
    let thick = if matches!(panel_pos, "left" | "right") {
        m.panel_height.max(44)
    } else {
        m.panel_height
    };
    let dock = markhor_core::read_toml_json(&markhor_core::config_file("dock.toml"));
    let dock_pos = dock.get("position").and_then(|v| v.as_str()).unwrap_or("bottom");
    let band = dock_reserve(m);
    let (mut l, mut r, mut t, mut b) = (0, 0, m.titlebar_height, 0);
    if !panel_hide {
        match panel_pos {
            "bottom" => b += thick,
            "left" => l += thick,
            "right" => r += thick,
            _ => t += thick,
        }
    }
    match dock_pos {
        "top" => t += band,
        "left" => l += band,
        "right" => r += band,
        _ => b += band,
    }
    fit_in_workarea(screen, default, (l, r, t, b), m.spacing_md)
}

/// Dock band a default window should clear, from the
/// same tokens + dock.toml Reminders' v0.0.164 geometry
/// used (now shared by every app). Autohide reserves
/// nothing.
fn dock_reserve(m: &Metrics) -> i32 {
    let cfg = markhor_core::read_toml_json(&markhor_core::config_file("dock.toml"));
    if cfg.get("autohide").and_then(|b| b.as_bool()).unwrap_or(false) {
        return 0;
    }
    cfg.get("icon_size").and_then(|i| i.as_i64()).map(|i| i as i32)
        .unwrap_or(m.dock_icon_size)
        .clamp(m.dock_min_icon, m.dock_max_icon)
        + 2 * m.dock_padding + 10 + m.dock_bottom_margin + m.spacing_md
}

/// Mark a shell overlay _NET_WM_STATE_ABOVE and raise it.
/// 2026-12-20 audit S12-001/S10-010: the Dock's 400 ms
/// restack deliberately slots BELOW ABOVE windows, but
/// context menus, the saver and banners never set the
/// state, so the Dock re-raised over open menus (covering
/// "Move to Trash") and over the screen saver.
pub fn mark_above(conn: &Conn, win: Window) {
    if let Ok(atoms) = markhor_x11::Atoms::load(conn) {
        mark_above_with_atoms(conn, win, &atoms);
    } else {
        let _ = conn.configure_window(win,
            &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
    }
}

/// [`mark_above`] with caller-cached atoms. Batch B:
/// Atoms::load interns ~40 atoms with a round-trip each;
/// menu open did it three times (open, mark_above,
/// push_level) — a visible chunk of "menus slow/glitch" on
/// RDP. Long-lived hosts cache Atoms once and pass them in.
pub fn mark_above_with_atoms(conn: &Conn, win: Window, atoms: &markhor_x11::Atoms) {
    let _ = conn.change_property32(
        PropMode::REPLACE, win, atoms.net_wm_state,
        AtomEnum::ATOM, &[atoms.net_wm_state_above]);
    let _ = conn.configure_window(win,
        &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
}

/// Open a normal app window (framed by markhor-wm): geometry from the
/// `MARKHOR_<APP>_GEOMETRY` env var when set ("x,y,w,h", used by the
/// proof scripts), else the given default. Returns
/// (connection, window, width, height); the window is mapped.
pub fn open_window(
    class: &str,
    title: &str,
    geo_env: &str,
    default: (i32, i32, i32, i32),
) -> (Conn, Window, i32, i32) {
    open_window_sized(class, title, geo_env, default, WindowSize::from_default(default))
}

// [`open_window`] with the app's declared [`WindowSize`].
// An explicit `MARKHOR_<APP>_GEOMETRY` is honoured
// exactly (proof scripts measure named sizes); the
// preferred default is fitted to the usable screen.
thread_local! {
    static EXPLICIT_NEXT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The next window's geometry is exact (sheets): the WM
/// must not restore the saved per-app size over it —
/// measured 2026-12-20, the 181px password sheet came
/// back 343px tall because the colour sheet ran first.
pub fn explicit_geometry_next() {
    EXPLICIT_NEXT.with(|c| c.set(true));
}

/// Mark an own-created window's geometry exact: the WM must
/// not restore the saved per-class size over it. For windows
/// created outside open_window_sized whose size is derived
/// from content (Screenshot annotate: image-fit size; it has
/// its own WM_CLASS since S13-252 so the chooser's saved size
/// no longer shrinks it) or from an explicit
/// proof env (Minder MARKHOR_FILES_GEOMETRY). Call before
/// mapping.
pub fn mark_explicit_geometry(conn: &Conn, win: Window) {
    if let Ok(c) = conn.intern_atom(false, b"_MARKHOR_EXPLICIT_GEOMETRY") {
        if let Ok(r) = c.reply() {
            markhor_x11::set_cardinal(conn, win, r.atom, &[1]);
        }
    }
}

thread_local! {
    static DIALOG_NEXT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The next window is a dialog/sheet (S16-014): declare
/// _NET_WM_WINDOW_TYPE_DIALOG + _NET_WM_STATE_SKIP_TASKBAR
/// before mapping, so the Dock does not invent a running
/// app tile (the green "M") for a portal sheet.
pub fn dialog_next() {
    DIALOG_NEXT.with(|c| c.set(true));
}

pub fn open_window_sized(
    class: &str,
    title: &str,
    geo_env: &str,
    default: (i32, i32, i32, i32),
    size: WindowSize,
) -> (Conn, Window, i32, i32) {
    let (conn, screen) = markhor_x11::connect().expect("connect to X server");
    let root = markhor_x11::root(&conn, screen);
    let theme = Theme::load();
    let fitted = {
        let m = theme.metrics();
        let (sw, sh) = markhor_x11::screen_size(&conn, screen);
        default_geometry((sw as i32, sh as i32), default, &m)
    };
    let (gx, gy, gw, gh) = match std::env::var(geo_env) {
        Ok(g) => {
            let parts: Vec<i32> = g.split(',').filter_map(|s| s.parse().ok()).collect();
            if parts.len() == 4 {
                (parts[0], parts[1], parts[2], parts[3])
            } else {
                fitted
            }
        }
        Err(_) => fitted,
    };
    // v0.0.151: theme-surface background pixel — the window
    // maps before the app's first present, and resize growth
    // exposes new area before the redraw lands; the server
    // fills both with the surface colour instead of undefined
    // white/black (the comp-off/RDP expose flash). The WM
    // re-applies it on theme change for framed clients.
    let surface_px = theme.colors.surface_pixel();
    let win = markhor_x11::create_window_bg(
        &conn,
        root,
        gx as i16,
        gy as i16,
        gw as u16,
        gh as u16,
        EventMask::BUTTON_PRESS
            | EventMask::BUTTON_RELEASE
            | EventMask::POINTER_MOTION
            | EventMask::KEY_PRESS
            | EventMask::EXPOSURE
            | EventMask::PROPERTY_CHANGE
            | EventMask::STRUCTURE_NOTIFY,
        false,
        Some(surface_px),
    )
    .expect("app window");
    markhor_x11::set_str_property(&conn, win, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), title);
    let class_inst = format!("{}\0{}\0", class, class);
    markhor_x11::set_str_property(&conn, win, AtomEnum::WM_CLASS.into(), AtomEnum::STRING.into(), &class_inst);
    // 2026-12-19: real ICCCM hints. First-party apps set
    // NONE, so the WM's only floor was 40 px and every app
    // could be crushed into a broken sliver (owner QEMU
    // test). The declared WindowSize (or the bounded
    // fallback) is published before mapping.
    set_size_hints(&conn, win, size);
    advertise_wm_delete(&conn, win);
    if DIALOG_NEXT.with(|c| c.replace(false)) {
        use x11rb::wrapper::ConnectionExt as _;
        if let Ok(atoms) = markhor_x11::Atoms::load(&conn) {
            let _ = conn.change_property32(PropMode::REPLACE, win,
                atoms.net_wm_window_type, AtomEnum::ATOM,
                &[atoms.net_wm_window_type_dialog]);
            let _ = conn.change_property32(PropMode::REPLACE, win,
                atoms.net_wm_state, AtomEnum::ATOM,
                &[atoms.net_wm_state_skip_taskbar]);
        }
    }
    if std::env::var(geo_env).is_ok() || EXPLICIT_NEXT.with(|c| c.replace(false)) {
        // Explicit geometry (proofs): the WM must not replace
        // it with the saved per-app size.
        mark_explicit_geometry(&conn, win);
    }
    let _ = conn.map_window(win);
    let _ = conn.flush();
    (conn, win, gw, gh)
}


// --- WM_DELETE_WINDOW --------------------------------------------------------
//
// 2026-12-19 audit blocker: every first-party app ignored
// WM_DELETE_WINDOW (xdotool windowclose closed 0 of 21).
// None advertised WM_PROTOCOLS and none handled the
// ClientMessage, so markhor-wm's red dot fell back to
// kill_client — the app died by X disconnect, and logout /
// another WM / any polite tool could not close it at all.
//
// Contract: every normal window advertises WM_DELETE_WINDOW
// (open_window does it; the own-window apps call
// advertise_wm_delete). poll_event intercepts the message:
// by default the process exits 0 (apps here save on edit,
// so there is nothing to flush). An app with real teardown
// — Notes' debounced save, a media child to stop, annotate
// marks to write — calls manual_close() once and checks
// take_close_request() when poll_event returns None.

thread_local! {
    static CLOSE_MANUAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static CLOSE_REQUESTED: std::cell::Cell<Option<Window>> = const { std::cell::Cell::new(None) };
    static WM_ATOMS: std::cell::Cell<Option<(u32, u32, u32)>> = const { std::cell::Cell::new(None) };
}

fn wm_atoms(conn: &Conn) -> Option<(u32, u32, u32)> {
    if let Some(a) = WM_ATOMS.with(|c| c.get()) {
        return Some(a);
    }
    let protocols = conn.intern_atom(false, b"WM_PROTOCOLS").ok()?.reply().ok()?.atom;
    let delete = conn.intern_atom(false, b"WM_DELETE_WINDOW").ok()?.reply().ok()?.atom;
    let ping = conn.intern_atom(false, b"_NET_WM_PING").ok()?.reply().ok()?.atom;
    WM_ATOMS.with(|c| c.set(Some((protocols, delete, ping))));
    Some((protocols, delete, ping))
}

/// Advertise WM_DELETE_WINDOW + _NET_WM_PING in
/// WM_PROTOCOLS (before mapping). Round-4: first-party
/// apps never advertised ping, so a hung Markhor app got
/// no Force Quit dialog from the WM's hung detection.
pub fn advertise_wm_delete(conn: &Conn, win: Window) {
    use x11rb::wrapper::ConnectionExt as _;
    if let Some((protocols, delete, ping)) = wm_atoms(conn) {
        let _ = conn.change_property32(PropMode::REPLACE, win, protocols, AtomEnum::ATOM, &[delete, ping]);
    }
}

/// Answer a _NET_WM_PING with the spec pong (same message
/// back to the root window). Returns true when the event
/// was a ping (consumed). Called from poll_event and
/// wm_delete_window_of so raw-loop apps pong too.
fn answer_wm_ping(conn: &Conn, event: &Event) -> bool {
    use x11rb::protocol::xproto::ClientMessageEvent;
    let Event::ClientMessage(e) = event else { return false };
    let Some((protocols, _, ping)) = wm_atoms(conn) else { return false };
    let data = e.data.as_data32();
    if e.type_ != protocols || data[0] != ping {
        return false;
    }
    {
        let pong = ClientMessageEvent::new(32, e.window, protocols,
            [ping, data[1], e.window, 0, 0]);
        let _ = conn.send_event(false, markhor_x11::root(conn, 0),
            x11rb::protocol::xproto::EventMask::SUBSTRUCTURE_NOTIFY
                | x11rb::protocol::xproto::EventMask::SUBSTRUCTURE_REDIRECT,
            pong);
        let _ = conn.flush();
    }
    true
}

/// Pure ICCCM check: a WM_PROTOCOLS ClientMessage whose first
/// data word is WM_DELETE_WINDOW.
pub fn is_wm_delete(type_: u32, data0: u32, protocols: u32, delete: u32) -> bool {
    protocols != 0 && type_ == protocols && data0 == delete
}

/// The window a WM_DELETE_WINDOW event asks to close, if this
/// event is one. For raw event loops (Files, Settings).
pub fn wm_delete_window_of(conn: &Conn, event: &Event) -> Option<Window> {
    // Pings are answered here too (raw-loop apps never see
    // poll_event); a ping is not a close request.
    if answer_wm_ping(conn, event) {
        return None;
    }
    let Event::ClientMessage(e) = event else { return None };
    let (protocols, delete, _) = wm_atoms(conn)?;
    is_wm_delete(e.type_, e.data.as_data32()[0], protocols, delete).then_some(e.window)
}

/// Opt out of poll_event's default clean exit: the app checks
/// take_close_request() itself and does its own teardown.
pub fn manual_close() {
    CLOSE_MANUAL.with(|c| c.set(true));
}

/// The pending WM_DELETE target, if one arrived (manual mode).
pub fn take_close_request() -> Option<Window> {
    CLOSE_REQUESTED.with(|c| c.take())
}

/// Poll one event with a small sleep; None = nothing right now.
///
/// Display loss is fatal, exactly as in the shell surfaces
/// (markhor-wm/panel/dock break out of their loops on Err): when the
/// X connection dies — logout, xrdp session teardown, X server
/// death — poll_for_event returns Err immediately on every
/// call, so swallowing it as "nothing right now" turned every
/// appkit app into an orphan busy-spinning at ~100% CPU
/// forever (owner incident 2026-12-14: markhor-calendar held a
/// whole core for 2 days after his RDP session ended, load
/// ~1.0 on the 2-core box, RDP stuttering). Exit promptly
/// instead; a GUI app has nothing to do without its display.
thread_local! {
    /// One non-motion event stashed by motion coalescing.
    static PENDING_EVENT: std::cell::RefCell<Option<Event>> =
        const { std::cell::RefCell::new(None) };
}

pub fn poll_event(conn: &Conn) -> Option<Event> {
    // r300fix5 (owner: new apps very slow): apps handle one
    // event per loop then sleep, so a pointer-motion flood
    // queued dozens of stale hovers, each paying a full
    // redraw. Coalesce consecutive MotionNotify to the
    // latest; the first non-motion event is stashed for
    // the next call, never dropped.
    let first = PENDING_EVENT.with(|p| p.borrow_mut().take());
    let first = match first {
        Some(e) => Some(e),
        None => match conn.poll_for_event() {
            Ok(e) => e,
            Err(e) => {
                markhor_core::log(
                    "markhor-appkit",
                    &format!("display connection lost ({e}); exiting"),
                );
                std::process::exit(1);
            }
        },
    };
    let first = match first {
        Some(Event::MotionNotify(_)) => {
            let mut latest = first;
            loop {
                match conn.poll_for_event() {
                    Ok(Some(e @ Event::MotionNotify(_))) => latest = Some(e),
                    Ok(Some(other)) => {
                        PENDING_EVENT.with(|p| *p.borrow_mut() = Some(other));
                        break;
                    }
                    Ok(None) => break,
                    Err(e) => {
                        markhor_core::log(
                            "markhor-appkit",
                            &format!("display connection lost ({e}); exiting"),
                        );
                        std::process::exit(1);
                    }
                }
            }
            latest
        }
        other => other,
    };
    match first {
        Some(e) => {
            if answer_wm_ping(conn, &e) {
                return None;
            }
            if let Some(win) = wm_delete_window_of(conn, &e) {
                if CLOSE_MANUAL.with(|c| c.get()) {
                    CLOSE_REQUESTED.with(|c| c.set(Some(win)));
                    return None;
                }
                markhor_core::log("markhor-appkit", &format!("WM_DELETE_CLOSE win={win:#x}"));
                println!("WM_DELETE_CLOSE win={win:#x}");
                let _ = conn.flush();
                std::process::exit(0);
            }
            Some(e)
        }
        None => {
            // Block on the X socket (perf 2026-12-23): input
            // wakes instantly instead of waiting out a 20 ms
            // sleep; the timeout keeps caller tick cadence.
            markhor_x11::wait_readable(conn, 20);
            None
        }
    }
}

// --- Keyboard ----------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum Key {
    Char(char),
    Enter,
    Backspace,
    Escape,
    Tab,
    Left,
    Right,
    Up,
    Down,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
    /// R5: Menu key (context-menu key), Shift+F10 peer.
    Menu,
}

/// Decode an X keycode (evdev layout, as the rest of the shell
/// assumes) into an editing key. Shift and Caps state come from the
/// event's state mask.
pub fn decode_key(detail: u8, state: u16) -> Option<Key> {
    match detail {
        9 => return Some(Key::Escape),
        22 => return Some(Key::Backspace),
        36 | 104 => return Some(Key::Enter), // Return, KP_Enter
        23 => return Some(Key::Tab),
        65 => return Some(Key::Char(' ')),
        113 => return Some(Key::Left),
        114 => return Some(Key::Right),
        111 => return Some(Key::Up),
        116 => return Some(Key::Down),
        119 => return Some(Key::Delete),
        110 => return Some(Key::Home),
        115 => return Some(Key::End),
        112 => return Some(Key::PageUp),
        117 => return Some(Key::PageDown),
        135 => return Some(Key::Menu),
        _ => {}
    }
    let shift = state & 1 != 0;
    let (base, shifted) = match detail {
        24..=33 => {
            let i = (detail - 24) as usize;
            ("qwertyuiop".chars().nth(i)?, "QWERTYUIOP".chars().nth(i)?)
        }
        38..=46 => {
            let i = (detail - 38) as usize;
            ("asdfghjkl".chars().nth(i)?, "ASDFGHJKL".chars().nth(i)?)
        }
        52..=58 => {
            let i = (detail - 52) as usize;
            ("zxcvbnm".chars().nth(i)?, "ZXCVBNM".chars().nth(i)?)
        }
        10..=19 => {
            let i = (detail - 10) as usize;
            ("1234567890".chars().nth(i)?, "!@#$%^&*()".chars().nth(i)?)
        }
        20 => ('-', '_'),
        21 => ('=', '+'),
        34 => ('[', '{'),
        35 => (']', '}'),
        47 => (';', ':'),
        48 => ('\'', '"'),
        49 => ('`', '~'),
        51 => ('\\', '|'),
        59 => (',', '<'),
        60 => ('.', '>'),
        61 => ('/', '?'),
        _ => return None,
    };
    Some(Key::Char(if shift { shifted } else { base }))
}

/// v0.0.224: decode a server KEYSYM (not a keycode). The
/// hardcoded evdev keycodes in decode_key are only right on a
/// local Xorg/Xvfb keymap; on the owner's RDP path (xrdp /
/// Remmina layout) arrows can arrive on other keycodes or as
/// keypad keysyms, and were silently dropped (Moonlight
/// Up/Down dead while typing worked). Keysyms are layout-
/// truth: Up is Up wherever it sits. Pure.
pub fn keysym_key(keysym: u32) -> Option<Key> {
    Some(match keysym {
        0xff1b => Key::Escape,
        0xff08 => Key::Backspace,
        0xff0d | 0xff8d => Key::Enter, // Return, KP_Enter
        0xff09 | 0xff89 => Key::Tab,   // Tab, KP_Tab
        0xff51 | 0xff96 => Key::Left,  // Left, KP_Left
        0xff52 | 0xff97 => Key::Up,    // Up, KP_Up
        0xff53 | 0xff98 => Key::Right, // Right, KP_Right
        0xff54 | 0xff99 => Key::Down,  // Down, KP_Down
        0xffff | 0xff9f => Key::Delete,
        0xff50 | 0xff95 => Key::Home,
        0xff57 | 0xff9c => Key::End,
        0xff55 | 0xff9a => Key::PageUp,
        0xff56 | 0xff9b => Key::PageDown,
        0xff67 => Key::Menu,
        // Keypad digits/operators type their characters.
        0xffb0..=0xffb9 => Key::Char((b'0' + (keysym - 0xffb0) as u8) as char),
        0xffaa => Key::Char('*'),
        0xffab => Key::Char('+'),
        0xffad => Key::Char('-'),
        0xffae => Key::Char('.'),
        0xffaf => Key::Char('/'),
        0xffbd => Key::Char('='),
        // Printable ASCII keysyms are the character itself
        // (shift level already applied by the keymap lookup).
        0x20..=0x7e => Key::Char(keysym as u8 as char),
        // S12-013: Latin-1 keysyms (é ü ñ ç … on European
        // layouts, direct or via AltGr) ARE their codepoint,
        // and X Unicode keysyms are 0x01000000 + codepoint.
        // Both used to be dropped, so accented text was
        // impossible in Markhor apps on those layouts.
        0xa0..=0xff => Key::Char(char::from_u32(keysym)?),
        0x0100_0100..=0x0110_ffff =>
            Key::Char(char::from_u32(keysym - 0x0100_0000)?),
        0x20ac => Key::Char('\u{20ac}'),
        // R29: legacy script keysyms (verified against
        // keysymdef.h: every defined keysym in each range
        // shares the offset). Arabic/Hebrew/Greek/Thai
        // layouts that emit legacy keysyms instead of
        // Unicode keysyms typed NOTHING before — Urdu/
        // Arabic input only worked on phonetic layouts
        // that happen to use 0x01000000+codepoint.
        0x05a0..=0x05ff => Key::Char(char::from_u32(keysym + 0x60)?), // Arabic
        0x0da0..=0x0dff => Key::Char(char::from_u32(keysym + 0x60)?), // Thai
        0x0ce0..=0x0cfa => Key::Char(char::from_u32(keysym - 0x710)?), // Hebrew
        0x07c1..=0x07f9 => Key::Char(char::from_u32(keysym - 0x430)?), // Greek
        0x06a4..=0x06ac => Key::Char(char::from_u32(keysym - 0x250)?), // Cyrillic ext
        0x06b4..=0x06bc => Key::Char(char::from_u32(keysym - 0x2b0)?),
        0x06c1..=0x06d0 => Key::Char(char::from_u32(keysym - 0x291)?),
        0x06e1..=0x06f0 => Key::Char(char::from_u32(keysym - 0x2d1)?),
        _ => return None,
    })
}

/// S12-013 dead-key composition: dead_acute + e = é etc.
/// State is thread-local (one UI thread per app; Keymap
/// itself is a shared immutable snapshot). Full CJK IME
/// (IBus/XIM preedit) is NOT this — honest remaining gap in
/// docs/KNOWN-LIMITS.md; this closes European dead keys.
fn dead_key_name(keysym: u32) -> Option<char> {
    Some(match keysym {
        0xfe50 => '\u{0300}', // grave
        0xfe51 => '\u{0301}', // acute
        0xfe52 => '\u{0302}', // circumflex
        0xfe53 => '\u{0303}', // tilde
        0xfe54 => '\u{0304}', // macron
        0xfe55 => '\u{0306}', // breve
        0xfe56 => '\u{0307}', // dot above
        0xfe57 => '\u{0308}', // diaeresis
        0xfe58 => '\u{030a}', // ring above
        0xfe5a => '\u{0328}', // ogonek
        0xfe5b => '\u{030c}', // caron
        0xfe5c => '\u{0327}', // cedilla (XK_dead_cedilla is fe59 in some maps)
        0xfe59 => '\u{0327}',
        0xfe5d => '\u{030b}', // double acute
        _ => return None,
    })
}

/// Compose base + combining mark into the precomposed
/// character when one exists in Latin-1/Latin Extended-A
/// (the common table); otherwise None (caller emits base).
pub fn compose_dead(mark: char, base: char) -> Option<char> {
    // (mark, bases, composed) rows, aligned by position.
    const ROWS: &[(char, &str, &str)] = &[
        ('\u{0300}', "aeiouAEIOU", "àèìòùÀÈÌÒÙ"),
        ('\u{0301}', "aeiouyAEIOUYcnszlrCN", "áéíóúýÁÉÍÓÚÝćńśźĺŕĆŃ"),
        ('\u{0302}', "aeiouAEIOUcghsj", "âêîôûÂÊÎÔÛĉĝĥŝĵ"),
        ('\u{0303}', "aonAON", "ãõñÃÕÑ"),
        ('\u{0304}', "aeiouAEIOU", "āēīōūĀĒĪŌŪ"),
        ('\u{0306}', "aeiouAEIOUg", "ăĕĭŏŭĂĔĬŎŬğ"),
        ('\u{0307}', "cegzCEGZ", "ċėġżĊĖĠŻ"),
        ('\u{0308}', "aeiouyAEIOU", "äëïöüÿÄËÏÖÜ"),
        ('\u{030a}', "aA", "åÅ"),
        ('\u{0327}', "cCstST", "çÇşţŞŢ"),
        ('\u{030c}', "cdenrstzCDENRSTZ", "čďěňřšťžČĎĚŇŘŠŤŽ"),
        ('\u{030b}', "ouOU", "őűŐŰ"),
        ('\u{0328}', "aeAE", "ąęĄĘ"),
    ];
    for (m, bases, out) in ROWS {
        if *m == mark {
            let i = bases.chars().position(|c| c == base)?;
            return out.chars().nth(i);
        }
    }
    None
}

thread_local! {
    static PENDING_DEAD: std::cell::Cell<Option<char>> =
        const { std::cell::Cell::new(None) };
}

/// v0.0.224: a snapshot of the server keyboard mapping
/// (get_keyboard_mapping), refreshed by callers when a
/// surface opens so a layout change / RDP keymap is picked
/// up. decode() resolves detail->keysym first and falls
/// back to the evdev keycode table only when the server
/// gives no usable keysym.
pub struct Keymap {
    min_keycode: u8,
    per: usize,
    keysyms: Vec<u32>,
}

impl Keymap {
    pub fn load(conn: &Conn) -> Option<Keymap> {
        let setup = conn.setup();
        let (min, max) = (setup.min_keycode, setup.max_keycode);
        let reply = conn
            .get_keyboard_mapping(min, max - min + 1)
            .ok()?
            .reply()
            .ok()?;
        let per = reply.keysyms_per_keycode as usize;
        if per == 0 {
            return None;
        }
        Some(Keymap { min_keycode: min, per, keysyms: reply.keysyms })
    }

    /// Keysym for `detail` at the shift level `state`
    /// selects (Caps Lock flips letters). 0 = unmapped.
    pub fn keysym(&self, detail: u8, state: u16) -> u32 {
        let idx = (detail as usize).saturating_sub(self.min_keycode as usize);
        let shift = state & 1 != 0;
        // R8: keypad keys carry nav keysyms at level 0 and
        // digits at level 1; NumLock (Mod2) selects digits,
        // Shift+NumLock inverts (XKB keypad behaviour).
        // Ignoring Mod2 meant numpad digits typed nothing
        // anywhere — including the lock screen password.
        let base = self.keysyms.get(idx * self.per).copied().unwrap_or(0);
        if self.per > 1 && (0xff95..=0xff9f).contains(&base) {
            let numlock = state & 0x10 != 0;
            if numlock != shift {
                let digit = self.keysyms.get(idx * self.per + 1)
                    .copied().unwrap_or(0);
                if digit != 0 { return digit; }
            }
            return base;
        }
        // S12-013: AltGr (Mod5, 0x80) selects levels 2/3 —
        // where European layouts keep @ € { } and accents.
        let level = if state & 0x80 != 0 && self.per > 2 {
            if shift && self.per > 3 { 3 } else { 2 }
        } else if shift && self.per > 1 { 1 } else { 0 };
        let ks = self.keysyms.get(idx * self.per + level).copied().unwrap_or(0);
        // Shifted level unmapped (some RDP maps): the base
        // keysym still names the key (arrows etc.).
        if ks == 0 && level > 0 {
            return self.keysyms.get(idx * self.per).copied().unwrap_or(0);
        }
        ks
    }

    pub fn decode(&self, detail: u8, state: u16) -> Option<Key> {
        let ks = self.keysym(detail, state);
        if let Some(mark) = dead_key_name(ks) {
            // Dead key: remember it, emit nothing yet. A
            // second dead key replaces the pending mark.
            PENDING_DEAD.with(|p| p.set(Some(mark)));
            return None;
        }
        if ks != 0 {
            if let Some(key) = keysym_key(ks) {
                // Caps Lock: letters flip case (the keymap
                // shift level alone does not carry it).
                if state & 2 != 0 {
                    if let Key::Char(c) = key {
                        if c.is_ascii_alphabetic() {
                            let flipped = if c.is_ascii_lowercase() {
                                c.to_ascii_uppercase()
                            } else {
                                c.to_ascii_lowercase()
                            };
                            return Some(Key::Char(flipped));
                        }
                    }
                }
                // Pending dead key composes with this char
                // (space = the mark's spacing form is skipped;
                // an uncomposable base types plainly).
                if let Key::Char(c) = key {
                    if let Some(mark) = PENDING_DEAD.with(|p| p.take()) {
                        if let Some(composed) = compose_dead(mark, c) {
                            return Some(Key::Char(composed));
                        }
                    }
                } else {
                    PENDING_DEAD.with(|p| p.set(None));
                }
                return Some(key);
            }
            // A real but non-editing keysym (F-keys,
            // modifiers, dead keys): not a character, and
            // NOT the evdev key that happens to share the
            // keycode on another layout.
            return None;
        }
        decode_key(detail, state)
    }
}

/// Apply an editing key to a single-line text field with a byte
/// cursor. Returns true when the text changed.
pub fn edit_line(text: &mut String, cursor: &mut usize, key: &Key) -> bool {
    // R21: a caller that stored a CHAR count as the byte
    // cursor (Minder search did) landed mid-codepoint on
    // Urdu text and panicked on the next keystroke. Clamp
    // to a char boundary first, whatever the caller held.
    *cursor = (*cursor).min(text.len());
    while *cursor > 0 && !text.is_char_boundary(*cursor) {
        *cursor -= 1;
    }
    match key {
        Key::Char(c) => {
            text.insert(*cursor, *c);
            *cursor += c.len_utf8();
            true
        }
        Key::Backspace => {
            if *cursor > 0 {
                let prev = text[..*cursor].chars().last().map(|c| c.len_utf8()).unwrap_or(0);
                *cursor -= prev;
                text.remove(*cursor);
                return true;
            }
            false
        }
        Key::Delete => {
            if *cursor < text.len() {
                text.remove(*cursor);
                return true;
            }
            false
        }
        Key::Left => {
            if *cursor > 0 {
                *cursor -= text[..*cursor].chars().last().map(|c| c.len_utf8()).unwrap_or(0);
            }
            false
        }
        Key::Right => {
            if *cursor < text.len() {
                *cursor += text[*cursor..].chars().next().map(|c| c.len_utf8()).unwrap_or(0);
            }
            false
        }
        Key::Home => {
            *cursor = 0;
            false
        }
        Key::End => {
            *cursor = text.len();
            false
        }
        _ => false,
    }
}

// --- Dates -------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date {
    pub y: i32,
    pub m: u32,
    pub d: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateTime {
    pub date: Date,
    pub h: u32,
    pub mi: u32,
    pub s: u32,
}

/// Days since 1970-01-01 for a civil date (Howard Hinnant).
pub fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y_adj = if m <= 2 { y - 1 } else { y };
    let era = if y_adj >= 0 { y_adj } else { y_adj - 399 } / 400;
    let yoe = (y_adj - era * 400) as i64;
    let mp = ((m + 9) % 12) as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era as i64 * 146097 + doe - 719468
}

pub fn civil_from_days(z: i64) -> Date {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    Date { y: (if m <= 2 { y + 1 } else { y }) as i32, m: m as u32, d: d as u32 }
}

/// 0 = Monday .. 6 = Sunday.
pub fn weekday(y: i32, m: u32, d: u32) -> usize {
    let days = days_from_civil(y, m, d);
    (((days + 3) % 7 + 7) % 7) as usize
}

pub fn days_in_month(y: i32, m: u32) -> u32 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    (days_from_civil(ny, nm, 1) - days_from_civil(y, m, 1)) as u32
}

pub const MONTHS: &[&str] = &[
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
];
pub const WEEKDAYS: &[&str] = &["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Local wall-clock now, in-process via libc localtime_r
/// (honours TZ/DST; perf 2026-12-23 — this forked `date` on
/// paint paths in Clock/Calendar/Reminders). Falls back to
/// UTC civil only if localtime_r refuses.
pub fn now_local() -> DateTime {
    if let Some(p) = markhor_core::local_time_parts() {
        return DateTime {
            date: Date { y: p.y, m: p.m, d: p.d },
            h: p.h,
            mi: p.mi,
            s: p.s,
        };
    }
    let secs = now_unix();
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    DateTime {
        date: civil_from_days(days),
        h: (rem / 3600) as u32,
        mi: ((rem % 3600) / 60) as u32,
        s: (rem % 60) as u32,
    }
}

/// Minutes since the epoch for a local DateTime, treating the wall
/// clock as if it were UTC — only ever compared against values
/// produced the same way (due-time checks, alarm checks).
pub fn to_epoch_min(dt: &DateTime) -> i64 {
    days_from_civil(dt.date.y, dt.date.m, dt.date.d) * 1440 + (dt.h * 60 + dt.mi) as i64
}

pub fn fmt_date(d: &Date) -> String {
    format!("{:04}-{:02}-{:02}", d.y, d.m, d.d)
}

/// R277 global long date: one spelling "Friday 1 January
/// 2027" (no comma, no padded day). Calendar Day title
/// had no comma, Widgets had "Friday,  1 January", Clock
/// hero dropped the year, Settings kept a private
/// month_name table. Invalid month clamps, never panics.
pub fn fmt_date_long(d: &Date) -> String {
    format!("{} {} {} {}", WEEKDAYS[weekday(d.y, d.m, d.d)],
        d.d, MONTHS[(d.m.clamp(1, 12) - 1) as usize], d.y)
}

/// R277: same spelling without the year (Clock hero,
/// Widgets clock card).
pub fn fmt_date_long_short(d: &Date) -> String {
    format!("{} {} {}", WEEKDAYS[weekday(d.y, d.m, d.d)],
        d.d, MONTHS[(d.m.clamp(1, 12) - 1) as usize])
}

/// R288 global table row fill: header selection wash /
/// zebra surface wash, one pair of alphas. Notes tables
/// hand-picked 0.28/0.55; Activity Monitor rows had no
/// zebra at all (macOS alternates). None = plain row.
pub const TABLE_HEADER_ALPHA: f64 = 0.28;
pub const TABLE_ZEBRA_ALPHA: f64 = 0.55;
pub fn table_row_fill(header: bool, zebra: bool, t: &Theme) -> Option<Rgba> {
    if header { Some(t.colors.c(&t.colors.selection).with_alpha(TABLE_HEADER_ALPHA)) }
    else if zebra { Some(t.colors.c(&t.colors.surface).with_alpha(TABLE_ZEBRA_ALPHA)) }
    else { None }
}

/// R298 global fraction-count label: "3 of 12 selected"
/// / "2/5 subtasks" one grouped, clamped spelling
/// (Files status + select-all status and Reminders
/// subtask count each hand-joined raw numbers).
pub fn fmt_selected(sel: usize, total: usize) -> String {
    let total = total.max(sel);
    format!("{} of {} selected",
        markhor_core::fmt_grouped(sel as u64),
        markhor_core::fmt_grouped(total as u64))
}
pub fn fmt_done_of(done: usize, total: usize, noun: &str) -> String {
    let total = total.max(done);
    format!("{}/{} {noun}",
        markhor_core::fmt_grouped(done as u64),
        markhor_core::fmt_grouped(total as u64))
}

/// R297 global untitled fallback: "Untitled" /
/// "Untitled <kind>" one spelling for empty titles
/// (Notes "Untitled", Podcasts "Untitled feed",
/// Calendar "Untitled event" each hand-rolled; a
/// whitespace-only title slipped through as blank).
pub fn untitled_label(kind: &str, title: &str) -> String {
    let t = title.trim();
    if !t.is_empty() { t.to_string() }
    else if kind.is_empty() { "Untitled".into() }
    else { format!("Untitled {kind}") }
}

/// R287 global priority marks/label: 0 none, 1 !,
/// 2 !!, 3 !!! (macOS Reminders). Row and editor each
/// matched by hand; a corrupt stored 9 sorted as top
/// priority but painted as none. Clamped once here.
pub fn priority_marks(p: i64) -> &'static str {
    match p.clamp(0, 3) { 1 => "! ", 2 => "!! ", 3 => "!!! ", _ => "" }
}
pub fn priority_label(p: i64) -> &'static str {
    match p.clamp(0, 3) {
        1 => "Priority: Low !",
        2 => "Priority: Medium !!",
        3 => "Priority: High !!!",
        _ => "Priority: None",
    }
}

/// R286 global repeat label: "Never" / "Every day" /
/// "Every 3 days" one display spelling. Calendar said
/// "Every day", Reminders rows said "daily" /
/// "every-3-days" (its machine label leaking into UI).
pub fn fmt_repeat(unit: &str, every: i64) -> String {
    let (one, many) = match unit {
        "day" | "daily" => ("day", "days"),
        "week" | "weekly" => ("week", "weeks"),
        "month" | "monthly" => ("month", "months"),
        "year" | "yearly" => ("year", "years"),
        _ => return "Never".into(),
    };
    if every <= 1 { format!("Every {one}") }
    else { format!("Every {} {many}", markhor_core::fmt_grouped(every as u64)) }
}

/// R285 global coordinate spelling: "31.5204\u{b0} N,
/// 74.3587\u{b0} E" (macOS Maps) instead of signed raw
/// decimals repeated at six Maps sites. Clamped to
/// valid lat/lon, -0 normalised, corrupt reads 0.
pub fn fmt_coord(lat: f64, lon: f64) -> String {
    let la = if lat.is_finite() { lat.clamp(-90.0, 90.0) } else { 0.0 };
    let lo = if lon.is_finite() { lon.clamp(-180.0, 180.0) } else { 0.0 };
    format!("{:.4}\u{b0} {}, {:.4}\u{b0} {}",
        la.abs(), if la < 0.0 { "S" } else { "N" },
        lo.abs(), if lo < 0.0 { "W" } else { "E" })
}

/// R284 global temperature: "21\u{b0}C" / "70\u{b0}F" one
/// spelling, no space before the degree (Weather had
/// none, Settings battery/disk had "21 \u{b0}C"), and -0
/// normalised (a -0.4\u{b0} reading read "-0\u{b0}C").
pub fn fmt_temp_c(c: f64, fahrenheit: bool) -> String {
    let v = if fahrenheit { c * 9.0 / 5.0 + 32.0 } else { c };
    let v = if v.is_finite() { v.round() } else { 0.0 };
    format!("{}\u{b0}{}", v as i64, if fahrenheit { "F" } else { "C" })
}

/// R282 global zoom spelling: scale -> "100%". Whole
/// percent at/above 10%, one decimal below (fit-to-page
/// on a huge image read "0%" with {:.0} in Preview and
/// Photos). Corrupt scale reads 0%.
pub fn fmt_zoom(scale: f64) -> String {
    let pct = if scale.is_finite() { (scale * 100.0).clamp(0.0, 100_000.0) } else { 0.0 };
    if pct < 10.0 && pct > 0.0 { format!("{pct:.1}%") } else { format!("{pct:.0}%") }
}

/// R281 global index-of-total: "Page 3 of 12" one
/// spelling, grouped numbers, index clamped inside
/// the total (a stale idx past the end read "13 of 12").
/// Empty label gives bare "3 of 12" (Photos viewer).
pub fn fmt_index_of(label: &str, idx0: usize, total: usize) -> String {
    let total = total.max(1);
    let n = (idx0 + 1).min(total);
    let core = format!("{} of {}", markhor_core::fmt_grouped(n as u64),
        markhor_core::fmt_grouped(total as u64));
    if label.is_empty() { core } else { format!("{label} {core}") }
}

/// R280 global percent: one spelling, clamped 0-100.
/// Signal/battery/charge sites clamped by hand
/// (min(100), clamp(0,100)) while volume/brightness
/// printed raw — a backend reporting 101 or -1 read
/// literally in one place and clamped in another.
pub fn fmt_percent(p: i64) -> String {
    format!("{}%", p.clamp(0, 100))
}

/// R279 global password mask: one dot per character,
/// capped at 32 so a long passphrase cannot overflow
/// the field (Lock capped, Greeter/Portal did not).
pub const PASSWORD_MASK_MAX: usize = 32;
pub fn password_mask(text: &str) -> String {
    "\u{2022}".repeat(text.chars().count().min(PASSWORD_MASK_MAX))
}

/// R277: "January 2027" month title, one spelling.
pub fn fmt_month_year(y: i32, m: u32) -> String {
    format!("{} {}", MONTHS[(m.clamp(1, 12) - 1) as usize], y)
}

/// R253 global relative day: one spelling for "when" —
/// Today / Yesterday / Tomorrow, weekday name within the
/// coming week (macOS Reminders/Calendar), ISO date
/// beyond that. Reminders said "Today" or raw ISO,
/// Calendar notifications always raw ISO, Files groups
/// had no Yesterday at all.
pub fn relative_day_label(d: &Date, today: &Date) -> String {
    let diff = days_from_civil(d.y, d.m, d.d)
        - days_from_civil(today.y, today.m, today.d);
    match diff {
        0 => "Today".into(),
        -1 => "Yesterday".into(),
        1 => "Tomorrow".into(),
        2..=6 => WEEKDAYS[weekday(d.y, d.m, d.d)].into(),
        _ => fmt_date(d),
    }
}

/// R253: Files date-group bucket for an mtime age in
/// seconds. Future mtimes (clock skew, copied files)
/// read Today, never a negative-age fallthrough.
pub fn relative_age_group(age_secs: i64) -> &'static str {
    match age_secs {
        i64::MIN..86_400 => "Today",
        86_400..172_800 => "Yesterday",
        172_800..604_800 => "Previous 7 Days",
        604_800..2_592_000 => "Previous 30 Days",
        _ => "Earlier",
    }
}

/// R254 global duration: one m:ss / h:mm:ss spelling for
/// media + timers. Music truncated and never rolled to
/// hours ("75:00"), Player rounded but same, Podcasts
/// rounded with hours, Voice Memos clamped, Clock timer
/// hand-rolled. Round to nearest second (position labels
/// must reach the track length), hours from 1:00:00,
/// corrupt input reads 0:00.
pub fn fmt_duration(secs: f64) -> String {
    let s = if secs.is_finite() { secs.clamp(0.0, 359_999.0).round() as i64 } else { 0 };
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

pub fn fmt_time(h: u32, mi: u32) -> String {
    format!("{:02}:{:02}", h, mi)
}

pub fn parse_date(s: &str) -> Option<Date> {
    let p: Vec<i64> = s.split('-').filter_map(|x| x.parse().ok()).collect();
    if p.len() == 3 && p[0] > 0 && (1..=12).contains(&p[1]) && p[2] >= 1 && p[2] <= 31 {
        Some(Date { y: p[0] as i32, m: p[1] as u32, d: p[2] as u32 })
    } else {
        None
    }
}

pub fn parse_time(s: &str) -> Option<(u32, u32)> {
    let p: Vec<u32> = s.split(':').filter_map(|x| x.parse().ok()).collect();
    if p.len() == 2 && p[0] < 24 && p[1] < 60 {
        Some((p[0], p[1]))
    } else {
        None
    }
}

// --- Stores ------------------------------------------------------------------

pub fn load_json(path: &std::path::Path) -> serde_json::Value {
    // Round-4 audit: a torn/corrupt store (Calendar,
    // Reminders, Contacts, Music, Stickies, Photos...)
    // read as Null = empty, and the next save silently
    // wiped the original. Preserve the corrupt bytes
    // beside it (same contract as config files) so the
    // data is recoverable, then fall back to empty.
    match std::fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(e) => {
                markhor_core::preserve_corrupt(path, &text);
                eprintln!("[markhor-appkit] corrupt JSON store {} preserved as .corrupt: {}",
                    path.display(), e);
                serde_json::Value::Null
            }
        },
        Err(_) => serde_json::Value::Null,
    }
}

/// Atomic save (temp + fsync + rename via core): a crash
/// or power loss mid-write can never truncate the store.
/// Returns false and logs on failure instead of the old
/// silent `let _ =` (disk-full/permission-denied saves
/// looked successful and the data was simply gone).
pub fn save_json(path: &std::path::Path, v: &serde_json::Value) -> bool {
    let text = match serde_json::to_string_pretty(v) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("[markhor-appkit] save_json {}: {}", path.display(), e);
            return false;
        }
    };
    match markhor_core::write_atomic(path, &text) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("[markhor-appkit] save_json {} failed: {}", path.display(), e);
            false
        }
    }
}

// --- Images ------------------------------------------------------------------

/// Load an image file as a cairo surface, using the shared disk
/// cache at ~/.cache/markhor/thumbs: PNGs decode in-process, other
/// formats are converted once via ImageMagick when present. `px`
/// bounds the longest side of the cached conversion. Returns None
/// when the image cannot be decoded on this system.
/// Downscale to at most `px` on the long side
/// (identity when already small).
fn downscale_surface(src: &cairo::ImageSurface, px: i32) -> cairo::ImageSurface {
    let (iw, ih) = (src.width(), src.height());
    let longest = iw.max(ih);
    if longest <= px.max(1) || longest <= 0 {
        return src.clone();
    }
    let s = px.max(1) as f64 / longest as f64;
    let (ow, oh) = (
        ((iw as f64 * s).round() as i32).max(1),
        ((ih as f64 * s).round() as i32).max(1),
    );
    let Ok(out) = cairo::ImageSurface::create(cairo::Format::ARgb32, ow, oh) else {
        return src.clone();
    };
    if let Ok(ctx) = cairo::Context::new(&out) {
        ctx.scale(s, s);
        let _ = ctx.set_source_surface(src, 0.0, 0.0);
        let _ = ctx.paint();
    }
    out
}

pub fn load_image_cached(path: &std::path::Path, px: i32) -> Option<cairo::ImageSurface> {
    // v0.0.229: PNG/JPEG/WebP decode in-process
    // (markhor-render); ImageMagick below is only the
    // fallback for other formats (BMP/GIF/TIFF).
    if let Some(s) = markhor_render::load_image_surface(path) {
        return Some(downscale_surface(&s, px));
    }
    let mut h: u64 = 1469598103934665603;
    for b in path.to_string_lossy().bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    // Nanosecond mtime + size in the key: an in-place edit
    // (image_edit rotate/crop/…) within the same second as the
    // cached conversion must not serve the pre-edit pixels.
    let meta = std::fs::metadata(path).ok();
    let mtime = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let size = meta.map(|m| m.len()).unwrap_or(0);
    let dir = markhor_core::home_dir().join(".cache/markhor/thumbs");
    let _ = std::fs::create_dir_all(&dir);
    let cache = dir.join(format!("{:x}-{}-{}-{}.png", h, mtime, size, px));
    if !cache.exists() {
        let geo = format!("{}x{}>", px, px);
        // Batch B: bounded convert (was: unbounded wait on
        // the paint path for exotic formats).
        let _ = crate::hw_async::run_timed("convert",
            &[&path.to_string_lossy(), "-auto-orient", "-thumbnail",
              &geo, &cache.to_string_lossy()],
            std::time::Duration::from_secs(10));
        // R40: thumbs cache is bounded (64 MiB).
        markhor_core::prune_cache_dir_throttled(
            &dir, 64 * 1024 * 1024, 32);
    }
    if let Ok(mut f) = std::fs::File::open(&cache) {
        if let Ok(s) = cairo::ImageSurface::create_from_png(&mut f) {
            return Some(s);
        }
    }
    None
}

// --- Notifications -----------------------------------------------------------

/// Post a desktop notification through the session's real
/// org.freedesktop.Notifications service (markhor-notify). Falls back to
/// the notify-send binary, then gives up honestly (returns false).
pub fn notify(app: &str, summary: &str, body: &str, icon: &str) -> bool {
    let attempt = (|| -> zbus::Result<u32> {
        // Batch B: bounded — a hung notification daemon must
        // not freeze the calling app (was: zbus default 25 s
        // method timeout + unbounded notify-send wait).
        let conn = zbus::blocking::connection::Builder::session()?
            .method_timeout(std::time::Duration::from_secs(3))
            .build()?;
        let proxy = zbus::blocking::Proxy::new(
            &conn,
            "org.freedesktop.Notifications",
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications",
        )?;
        let hints: std::collections::HashMap<&str, zbus::zvariant::Value> = std::collections::HashMap::new();
        proxy.call::<_, _, u32>(
            "Notify",
            &(
                app,
                0u32,
                icon,
                summary,
                body,
                Vec::<&str>::new(),
                hints,
                -1i32,
            ),
        )
    })();
    if attempt.is_ok() {
        return true;
    }
    crate::hw_async::run_timed(
        "notify-send",
        &["-a", app, "-i", icon, summary, body],
        std::time::Duration::from_secs(3),
    )
    .is_ok()
}

// --- Drawing helpers -----------------------------------------------------------

#[derive(Default, Clone)]
pub struct Hits {
    pub list: Vec<(i32, i32, i32, i32, String)>,
    /// v0.0.19: per-region kind + disabled flag, parallel to
    /// `list` (kept separate so existing tuple consumers hold).
    pub kinds: Vec<HitKind>,
    pub disabled: Vec<bool>,
}

impl Hits {
    pub fn clear(&mut self) {
        self.list.clear();
        self.kinds.clear();
        self.disabled.clear();
    }
    pub fn push(&mut self, x: i32, y: i32, w: i32, h: i32, action: &str) {
        self.push_kind(x, y, w, h, action, HitKind::Button);
    }
    pub fn push_kind(&mut self, x: i32, y: i32, w: i32, h: i32, action: &str, kind: HitKind) {
        self.list.push((x, y, w, h, action.to_string()));
        self.kinds.push(kind);
        self.disabled.push(false);
    }
    pub fn push_disabled(&mut self, x: i32, y: i32, w: i32, h: i32, action: &str) {
        self.push_kind(x, y, w, h, action, HitKind::Button);
        if let Some(d) = self.disabled.last_mut() {
            *d = true;
        }
    }
    fn index_at(&self, x: i32, y: i32) -> Option<usize> {
        self.list
            .iter()
            .enumerate()
            .rev()
            .find(|(_, (hx, hy, hw, hh, _))| x >= *hx && x < hx + hw && y >= *hy && y < hy + hh)
            .map(|(i, _)| i)
    }
    pub fn at(&self, x: i32, y: i32) -> Option<String> {
        self.index_at(x, y).map(|i| self.list[i].4.clone())
    }
    pub fn kind_at(&self, x: i32, y: i32) -> HitKind {
        self.index_at(x, y)
            .and_then(|i| self.kinds.get(i).copied())
            .unwrap_or(HitKind::Plain)
    }
    pub fn is_disabled(&self, action: &str) -> bool {
        self.list
            .iter()
            .enumerate()
            .rev()
            .find(|(_, e)| e.4 == action)
            .map(|(i, _)| self.disabled.get(i).copied().unwrap_or(false))
            .unwrap_or(false)
    }
    /// Rect of the (last-registered) region for `action`.
    pub fn rect(&self, action: &str) -> Option<(i32, i32, i32, i32)> {
        self.list.iter().rev().find(|e| e.4 == action).map(|e| (e.0, e.1, e.2, e.3))
    }
    pub fn kind_of(&self, action: &str) -> HitKind {
        self.list
            .iter()
            .enumerate()
            .rev()
            .find(|(_, e)| e.4 == action)
            .and_then(|(i, _)| self.kinds.get(i).copied())
            .unwrap_or(HitKind::Plain)
    }
    /// Focusable enabled actions in visual reading order
    /// (Tab): top-to-bottom, left-to-right within a row
    /// band. R262: was registration (paint) order, so Tab
    /// jumped around whenever an app painted its toolbar
    /// after its content or its dialog buttons right-first.
    pub fn focus_order(&self) -> Vec<String> {
        let mut items: Vec<(i32, i32, String)> = Vec::new();
        for (i, e) in self.list.iter().enumerate() {
            let kind = self.kinds.get(i).copied().unwrap_or(HitKind::Plain);
            if kind.focusable()
                && !self.disabled.get(i).copied().unwrap_or(false)
                && !items.iter().any(|(_, _, a)| a == &e.4)
            {
                items.push((e.1, e.0, e.4.clone()));
            }
        }
        items.sort_by_key(|(y, _, _)| *y);
        // Row bands: y within 12px of the band's first
        // item reads left-to-right.
        let mut out: Vec<String> = Vec::new();
        let mut band: Vec<(i32, i32, String)> = Vec::new();
        let mut band_y: Option<i32> = None;
        for item in items {
            match band_y {
                Some(by) if item.0 - by <= 12 => band.push(item),
                _ => {
                    band.sort_by_key(|(_, x, _)| *x);
                    out.extend(band.drain(..).map(|(_, _, a)| a));
                    band_y = Some(item.0);
                    band.push(item);
                }
            }
        }
        band.sort_by_key(|(_, x, _)| *x);
        out.extend(band.into_iter().map(|(_, _, a)| a));
        out
    }
}

pub fn heading(ctx: &cairo::Context, x: i32, y: i32, m: &Metrics, t: &Theme, text: &str) {
    markhor_render::draw_text(ctx, x as f64, y as f64, &m.font_family, m.title_font_size, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), text);
}

/// v0.0.172: bounded heading for data-driven titles (a
/// contact name, a podcast feed title, a font family
/// name). The plain heading() above draws unbounded, so
/// a long value ran past its pane and over neighbouring
/// controls; heading_box ellipsises into max_w (the
/// draw_text_box rule) and returns the width actually
/// used, so callers can log/prove the bound. A
/// non-positive max_w draws nothing and returns 0 —
/// a pane too narrow for a heading shows none rather
/// than ink outside it. Fixed literal headings keep
/// heading().
pub fn heading_box(ctx: &cairo::Context, x: i32, y: i32, max_w: i32, m: &Metrics, t: &Theme, text: &str) -> f64 {
    if max_w <= 0 {
        return 0.0;
    }
    markhor_render::draw_text_box(ctx, x as f64, y as f64, max_w as f64, &m.font_family, m.title_font_size, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), text, false)
}

/// v0.0.175 measured form label column. Audit: the
/// Contacts editor put its fields at a fixed label_x +
/// 110 and the Calendar event editor at label_x + 96,
/// drawing the labels unbounded, so at font_size 17
/// "First name" (~105 px) touched the field box and
/// "Repeat until" ran under it. The column is now the
/// widest label measured at the current font_size plus
/// the spacing_md gap, floored at the caller's
/// *_label_column_min_width token (so the default text
/// size keeps the old geometry exact) and clamped so
/// the field keeps form_field_min_width in a narrow
/// pane — labels then ellipsise into label_max
/// (draw_text_box_vcenter) instead of overlapping the
/// field, macOS-style. Invariants: label_max + gap <=
/// col, col + field_w == avail_w (avail_w >= 0), and
/// field_w >= form_field_min_width whenever avail_w
/// allows it. Live-reloads with font_size/metrics like
/// every other geometry because it is recomputed from
/// the tokens on each paint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormLabelColumn {
    /// Label column width: fields start at label_x + col.
    pub col: i32,
    /// Width labels may use before ellipsising
    /// (col - spacing_md gap, floored at 0).
    pub label_max: i32,
    /// Field width left of the column (avail_w - col).
    pub field_w: i32,
    /// Widest measured label width (px, rounded up).
    pub widest: i32,
}

/// Pure geometry half of [`form_label_column`], split
/// out so the clamp/invariants are unit-testable
/// without a cairo surface.
pub fn form_label_column_geom(widest: f64, avail_w: i32, floor: i32, m: &Metrics) -> FormLabelColumn {
    let gap = m.spacing_md.max(0);
    let widest = widest.max(0.0).ceil() as i32;
    let want = floor.max(0).max(widest + gap);
    let max_col = (avail_w - m.form_field_min_width.max(0)).max(0);
    let col = want.min(max_col).min(avail_w.max(0));
    FormLabelColumn {
        col,
        label_max: (col - gap).max(0),
        field_w: (avail_w - col).max(0),
        widest,
    }
}

/// Measure `labels` at the current font_size and lay
/// out the label column inside `avail_w` (the editor
/// pane width from the label x to the fields' right
/// edge), floored at `floor` (the caller's
/// *_label_column_min_width token).
pub fn form_label_column(
    ctx: &cairo::Context,
    labels: &[&str],
    avail_w: i32,
    floor: i32,
    m: &Metrics,
) -> FormLabelColumn {
    let widest = labels
        .iter()
        .map(|l| markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, l).0)
        .fold(0.0_f64, f64::max);
    form_label_column_geom(widest, avail_w, floor, m)
}

/// v0.0.176 bounded measured button row: lay out
/// buttons of the given measured widths inside
/// `avail_w` with spacing_sm gaps. A row that fits
/// keeps its exact measured widths (default geometry
/// unchanged); a row that does not fit shrinks
/// proportionally so every button stays inside the
/// pane and clickable, labels ellipsising in-button
/// (button_state) instead of the last buttons running
/// off the window edge unreachable — the Contacts
/// footer at 560 wide / font_size 17 painted
/// "Export vCard" half off-screen and Add Photo
/// entirely off it. Buttons are held at the
/// button_min_width floor while the pane can afford
/// it (the excess is taken from the widest buttons);
/// when even the floors do not fit, the bound wins
/// and widths scale below the floor. Invariants:
/// sum(widths) + spacing_sm * (n - 1) <= avail_w
/// whenever avail_w >= 0, every width >= 0, and a
/// fitting row is returned unchanged. Pure.
/// R220 global loading paint: one spinner, one
/// skeleton row. Loading was bespoke per app — Maps
/// hand-drew its spinner arc, Store hand-drew skeleton
/// rows, Podcasts/Preview showed a static empty-state
/// icon with "Loading" text. One spinner (border track
/// + accent arc, caller supplies phase so reduce-motion
/// freezes it) and one skeleton row (icon block + two
/// text bars + action pill, border-alpha fills).
pub fn draw_spinner(ctx: &cairo::Context, cx: f64, cy: f64, r: f64,
                    phase: f64, t: &Theme) {
    ctx.set_line_width(2.5);
    ctx.set_line_cap(cairo::LineCap::Round);
    markhor_render::set(ctx, t.colors.c(&t.colors.border).with_alpha(0.7));
    ctx.new_path();
    ctx.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
    let _ = ctx.stroke();
    markhor_render::set(ctx, t.colors.c(&t.colors.accent));
    ctx.new_path();
    ctx.arc(cx, cy, r, phase, phase + std::f64::consts::TAU * 0.3);
    let _ = ctx.stroke();
}

/// Skeleton list row at (x, y) width w: icon block,
/// title/subtitle bars, action pill. Bars clamp inside
/// w so narrow panes never paint past the edge.
pub fn draw_skeleton_row(ctx: &cairo::Context, x: f64, y: f64, w: f64,
                         t: &Theme) {
    let skel = t.colors.c(&t.colors.border).with_alpha(0.45);
    let w = w.max(0.0);
    markhor_render::fill_rounded(ctx, x, y + 6.0, 34.0_f64.min(w), 34.0, 8.0, skel);
    let bar_x = x + 46.0;
    let bar_room = (w - 46.0).max(0.0);
    markhor_render::fill_rounded(ctx, bar_x, y + 10.0,
        (w * 0.42).min(280.0).min(bar_room), 12.0, 6.0, skel);
    markhor_render::fill_rounded(ctx, bar_x, y + 28.0,
        (w * 0.62).min(420.0).min(bar_room), 10.0, 5.0,
        skel.with_alpha(0.3));
    if w > 160.0 {
        markhor_render::fill_rounded(ctx, x + w - 96.0, y + 8.0,
            96.0, 28.0, 14.0, skel.with_alpha(0.35));
    }
}

/// R250 global pill radius: one capsule rule. Meter/
/// progress bars hand-wrote radius as half their height
/// (6px bar r3, 10px r5, 5px r2.5, 4px r2) across
/// Music, Photos, Preview, Player, Podcasts, Voice
/// Memos and Weather. One pill_radius(h).
pub fn pill_radius(h: f64) -> f64 { (h / 2.0).max(0.0) }

/// R258 global stepper width: one −/+ button width for
/// every stepper (Settings, Print copies, Photos
/// adjustments). Was literal 26/30/36 by app, so the
/// same control changed size between windows; scales
/// with button_height, floored at the old 30.
/// R259 global favourite star: one paint (systemOrange,
/// Bold, small_font_size so it tracks Text size) for
/// Files list/gallery and Photos grid. Was literal
/// 12pt in Files, font_size in Photos, colour spelled
/// at each site. Centred in (x, box_y, w, box_h).
/// R261: is a hover tooltip due? One delay token for
/// Dock labels and in-app tooltips alike.
/// R263 global drag ghost: one geometry + badge label
/// for the override-redirect ghost window and the
/// in-window fallback (was literal 150x30 at +14 in the
/// fallback vs token geometry in the window, and the
/// count badge printed the raw count — "1000" bursting
/// its disc). Returns (width, height, pointer offset).
/// R267 global list jump: selection after a Page/Home/
/// End jump, clamped (Spotlight results had Up/Down
/// only — paging 40 results took 40 presses). delta is
/// in rows; Home/End pass i32::MIN/MAX.
/// R268 global calendar-grid weekend column (Monday-
/// first grids: Sat=5, Sun=6). Weekend day numbers read
/// secondary in every month grid (Calendar, widget,
/// date picker) unless today/selected.
/// R269 global media transport labels: one spelling
/// for play/pause/resume across Music glyphs, Player
/// menu, Podcasts and Voice Memos (was Play/Pause/
/// Resume hand-picked per app).
/// R271 global capture dimension label placement:
/// pill above the selection, flipping below when the
/// selection touches the top edge (was white text at
/// ry-8 clamped to 12, overlapping the selection, and
/// window mode showed no dimensions at all).
/// R272 global print page-range validation: "" / "all"
/// or comma list of N / N-M (1-based, M>=N). Invalid
/// ranges were passed straight to lp, which failed
/// opaquely after Print was pressed.
/// R274 global map-pin paint: disc + tip + hole, tip
/// anchored at (x, y). Maps drew it twice with different
/// geometry (map pins tip +4, loading veil +13).
pub fn draw_map_pin(ctx: &cairo::Context, x: f64, y: f64,
                    fill: markhor_theme::Rgba, hole: markhor_theme::Rgba) {
    markhor_render::set(ctx, fill);
    ctx.arc(x, y - 14.0, 8.0, 0.0, std::f64::consts::TAU);
    let _ = ctx.fill();
    ctx.move_to(x - 6.0, y - 9.0);
    ctx.line_to(x + 6.0, y - 9.0);
    ctx.line_to(x, y);
    ctx.close_path();
    let _ = ctx.fill();
    markhor_render::set(ctx, hole);
    ctx.arc(x, y - 14.0, 3.2, 0.0, std::f64::consts::TAU);
    let _ = ctx.fill();
}

pub fn valid_page_range(s: &str) -> bool {
    let s = s.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("all") {
        return true;
    }
    s.split(',').all(|part| {
        let part = part.trim();
        if part.is_empty() {
            return false;
        }
        match part.split_once('-') {
            Some((a, b)) => {
                let (Ok(a), Ok(b)) = (a.trim().parse::<u32>(), b.trim().parse::<u32>())
                else { return false };
                a >= 1 && b >= a
            }
            None => part.parse::<u32>().map(|n| n >= 1).unwrap_or(false),
        }
    })
}

pub fn capture_label_y(sel_y: i32, sel_h: i32, screen_h: i32, label_h: i32) -> i32 {
    if sel_y >= label_h + 6 {
        sel_y - label_h - 6
    } else {
        (sel_y + sel_h + 6).min((screen_h - label_h).max(0))
    }
}

pub fn play_pause_label(is_current: bool, paused: bool) -> &'static str {
    if is_current && !paused {
        "Pause"
    } else if is_current {
        "Resume"
    } else {
        "Play"
    }
}

/// R269 transport glyph pair (Music buttons).
pub fn play_pause_glyph(playing: bool) -> &'static str {
    if playing { "\u{275a}\u{275a}" } else { "\u{25b6}" }
}

pub fn is_weekend_col(col: i32) -> bool {
    col == 5 || col == 6
}

pub fn list_jump(sel: i32, total: usize, delta: i32) -> i32 {
    if total == 0 {
        return 0;
    }
    sel.saturating_add(delta).clamp(0, total as i32 - 1)
}

pub fn drag_ghost_geom(label_w: i32, count: usize, m: &Metrics) -> (i32, i32, i32) {
    let icon = m.spacing_xl;
    let badge = m.spacing_lg;
    let badge_slots = 1 + if count > 1 { 1 } else { 0 };
    let w = (m.spacing_sm + icon + m.spacing_sm + label_w
        + badge_slots * (badge + m.spacing_xs) + m.spacing_sm)
        .clamp(m.spacing_xl * 5, m.menu_min_width + m.spacing_xl * 2);
    (w, m.button_height + m.spacing_sm, m.spacing_md)
}

/// Count badge text, capped so it fits its disc.
pub fn drag_badge_label(count: usize) -> String {
    if count > 99 { "99+".into() } else { count.to_string() }
}

pub fn tooltip_due(hover_elapsed_ms: u64, m: &Metrics) -> bool {
    hover_elapsed_ms >= m.tooltip_delay_ms
}

pub fn draw_favourite_star(ctx: &cairo::Context, x: f64, box_y: f64, w: f64, box_h: f64, m: &Metrics) {
    markhor_render::draw_text_box_vcenter(ctx, x, box_y, w, box_h,
        &m.font_family, m.small_font_size, markhor_render::Weight::Bold,
        markhor_theme::Rgba::rgb("#ff9f0a"), "\u{2605}", true);
}

pub fn stepper_button_width(m: &Metrics) -> i32 {
    (m.button_height + 4).max(30)
}

/// R249 global sidebar icon+label alignment: one label
/// edge. Files sidebar labels sat at a literal x=48
/// (icon 16 + file_sidebar_icon_size 24 + 8) at seven
/// sites, so changing the icon-size token overlapped or
/// stranded the label. One sidebar_label_x: icon edge +
/// icon size + spacing_sm gap.
/// R291 global card radius: floating cards (switcher,
/// Mission Control tiles) round at window_radius + 6,
/// one token instead of the magic +6.0 repeated at six
/// WM shape/fill/stroke sites — a drift there leaves
/// corner crescents (2026-12-21 grey-slab audit).
pub const CARD_RADIUS_EXTRA: f64 = 6.0;
pub fn card_radius(m: &Metrics) -> f64 {
    (m.window_radius + CARD_RADIUS_EXTRA).max(0.0)
}

/// R290 global icon-to-label gap: spacing_sm everywhere.
/// Sidebar rows used it via sidebar_label_x; Files tab
/// pills hand-placed the label 4px after a 16px icon
/// (x+28), half the desktop's gap.
pub fn icon_label_x(icon_x: f64, icon_size: f64, m: &Metrics) -> f64 {
    icon_x + icon_size + m.spacing_sm.max(0) as f64
}
pub fn sidebar_label_x(icon_x: f64, icon_size: f64, m: &Metrics) -> f64 {
    icon_label_x(icon_x, icon_size, m)
}

/// R248 global Differentiate Without Colour cue: one
/// shape cue. Only Control tiles honoured the token
/// (checkmark on on-tiles); Dock launching vs running
/// was colour/alpha only, Files tag identity was the
/// dot colour only. One draw_state_cue_ring: when the
/// token is on, a ring around the indicator so state
/// reads by shape, adopted Dock launching dot and
/// Files tag dots (initial letter in the dot).
pub fn draw_dot_label(ctx: &cairo::Context, cx: f64, cy: f64, r: f64,
                      colour: markhor_theme::Rgba, label: &str, m: &Metrics) {
    draw_dot(ctx, cx, cy, r, colour);
    if !m.differentiate_without_colour || label.is_empty() { return; }
    let lum = 0.2126 * colour.0 + 0.7152 * colour.1 + 0.0722 * colour.2;
    let ink = if lum > 0.6 { markhor_theme::Rgba(0.0, 0.0, 0.0, 1.0) }
        else { markhor_theme::Rgba(1.0, 1.0, 1.0, 1.0) };
    let initial: String = label.chars().take(1).collect();
    markhor_render::draw_text_box_vcenter(ctx, cx - r, cy - r, r * 2.0, r * 2.0,
        &m.font_family, r * 1.1, markhor_render::Weight::Bold, ink,
        &initial, true);
}
pub fn draw_state_cue_ring(ctx: &cairo::Context, cx: f64, cy: f64, r: f64,
                           colour: markhor_theme::Rgba, m: &Metrics) {
    if !m.differentiate_without_colour { return; }
    ctx.new_path();
    ctx.arc(cx, cy, r + 2.5, 0.0, std::f64::consts::TAU);
    markhor_render::set(ctx, colour);
    ctx.set_line_width(1.5);
    let _ = ctx.stroke();
}

/// R247 global divider grab zone: one hit test. Files
/// repeated (x - sidebar_w).abs() <= divider_grab_half_
/// width for press and cursor; Settings derived the
/// grab-zone start inline for its scrollbar strip. One
/// divider_grab / divider_grab_start pair so press,
/// cursor and neighbouring strips always agree.
pub fn divider_grab(x: i32, divider_x: i32, m: &Metrics) -> bool {
    (x - divider_x).abs() <= m.divider_grab_half_width
}
pub fn divider_grab_start(divider_x: i32, m: &Metrics) -> i32 {
    divider_x - m.divider_grab_half_width
}

/// R246 global indicator dots: one dot painter and
/// size scale. Running dot r2.25 (Dock), page dots and
/// pin dot r3.5 (Launcher, Notes), tag dot r4.5 (Files
/// x4), calendar colour dot r5.0 — each hand-painted
/// arc+set+fill. One draw_dot with DOT_R_* sizes.
pub const DOT_R_SMALL: f64 = 2.25;
pub const DOT_R_MED: f64 = 3.5;
pub const DOT_R_LARGE: f64 = 4.5;
pub fn draw_dot(ctx: &cairo::Context, cx: f64, cy: f64, r: f64,
                colour: markhor_theme::Rgba) {
    ctx.new_path();
    ctx.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
    markhor_render::set(ctx, colour);
    let _ = ctx.fill();
}

/// R245 global choice button: one selectable button.
/// Welcome (first-run) painted accent/surface fill with
/// a full-border stroke ON the rect and Semibold label;
/// greeter buttons/chips painted accent/background
/// fill, no border, Normal label. One draw_choice_
/// button: selected = accent pair, unselected = caller
/// fill + inset border, Semibold centred label.
pub fn draw_choice_button(ctx: &cairo::Context, x: f64, y: f64, w: f64, h: f64,
                          label: &str, selected: bool,
                          unselected_fill: markhor_theme::Rgba,
                          m: &Metrics, t: &Theme) {
    let (fill, ink) = if selected { t.colors.accent_pair() }
        else { (unselected_fill, t.colors.c(&t.colors.text)) };
    markhor_render::fill_rounded(ctx, x, y, w, h, m.control_radius, fill);
    if !selected {
        markhor_render::stroke_rounded(ctx, x + 0.5, y + 0.5,
            (w - 1.0).max(0.0), (h - 1.0).max(0.0), m.control_radius,
            t.colors.c(&t.colors.border).with_alpha(0.6), 1.0);
    }
    markhor_render::draw_text_box_vcenter(ctx, x, y, w, h, &m.font_family,
        m.font_size, markhor_render::Weight::Semibold, ink, label, true);
}

/// R244 global login card paint: one card for lock and
/// greeter. Lock card stroked border 0.7 ON its rect;
/// greeter card had no border and literal radii (24
/// card, 10 chips/field/buttons), its error line used
/// traffic_close. One draw_login_card (fill + inset
/// border 0.5); greeter radii now popover_card_radius/control_
/// radius tokens, error via error_ink.
pub fn draw_login_card(ctx: &cairo::Context, x: f64, y: f64, w: f64, h: f64,
                       radius: f64, fill: markhor_theme::Rgba, t: &Theme) {
    markhor_render::fill_rounded(ctx, x, y, w, h, radius, fill);
    markhor_render::stroke_rounded(ctx, x + 0.5, y + 0.5,
        (w - 1.0).max(0.0), (h - 1.0).max(0.0), radius,
        t.colors.c(&t.colors.border).with_alpha(POPUP_BORDER_ALPHA), 1.0);
}

/// R243 global disclosure chevron: one size and ink.
/// Settings rows painted lucide chevron-right 16px in
/// secondary at 0.7 (two sites, x offsets -20/-18);
/// Control tiles 16px in the tile sub ink. One
/// DISCLOSURE_CHEVRON size and disclosure_ink for
/// plain rows; filled tiles keep their contrast ink.
pub const DISCLOSURE_CHEVRON: f64 = 16.0;
pub fn disclosure_ink(t: &Theme) -> markhor_theme::Rgba {
    t.colors.c(&t.colors.text_secondary).with_alpha(0.7)
}

/// R242 global check disc: one filled check. Notes
/// (15px disc, check 10 Bold), Reminders (20px disc,
/// check caption Bold) and Settings wallpaper live-tile
/// (18px disc, check small Semibold) each hand-painted
/// arc + centred check with drifting glyph ratio/weight.
/// One draw_check_disc: check at 0.62 of diameter, Bold.
pub fn check_glyph_size(diameter: f64) -> f64 { (diameter * 0.62).max(1.0) }
pub fn draw_check_disc(ctx: &cairo::Context, cx: f64, cy: f64, diameter: f64,
                       fill: markhor_theme::Rgba, ink: markhor_theme::Rgba,
                       m: &Metrics) {
    ctx.new_path();
    ctx.arc(cx, cy, diameter / 2.0, 0.0, std::f64::consts::TAU);
    markhor_render::set(ctx, fill);
    let _ = ctx.fill();
    markhor_render::draw_text_box_vcenter(ctx, cx - diameter / 2.0,
        cy - diameter / 2.0, diameter, diameter, &m.font_family,
        check_glyph_size(diameter), markhor_render::Weight::Bold, ink,
        "\u{2713}", true);
}

/// R241 global notification banner geometry: one
/// layout. The banner painter hard-coded icon 16/36,
/// text x 62 and right inset 14, action_rects repeated
/// 62/14, the app-name line was unboxed (a long app
/// name ran past the card), the card hand-painted the
/// R238 popup paint, and the critical bar was a literal
/// #ff3b30. One banner_layout shared by paint and
/// action buttons; card via draw_popup_card, app line
/// boxed, critical bar via error_ink.
pub struct BannerLayout { pub icon_x: f64, pub icon_y: f64, pub icon: f64,
    pub text_x: f64, pub text_w: f64 }
pub fn banner_layout(w: f64) -> BannerLayout {
    let text_x = 62.0;
    BannerLayout { icon_x: 16.0, icon_y: 16.0, icon: 36.0,
        text_x, text_w: (w - text_x - 14.0).max(0.0) }
}

/// R240 global window minimum scaling: one formula.
/// Thirteen apps each copied the same window_min body
/// (font 11->20 lerps the min size between a compact
/// and a large-text pair). One scaled_window_min; each
/// app keeps only its two size pairs.
pub fn scaled_window_min(font_size: f64, w: (i32, i32), h: (i32, i32)) -> (i32, i32) {
    let t = ((font_size - 11.0) / 9.0).clamp(0.0, 1.0);
    let mix = |a: i32, b: i32| a + ((b - a) as f64 * t).round() as i32;
    (mix(w.0, w.1), mix(h.0, h.1))
}

/// R239 global drop-target ring: one drag feedback.
/// Files painted its drop ring as a 2px accent stroke
/// ON the target rect at six sites (half the stroke
/// outside, clipped where the target meets a pane
/// edge); the Dock inset its ring 1px. One
/// draw_drop_ring, stroke fully inside the target.
pub fn draw_drop_ring(ctx: &cairo::Context, x: f64, y: f64, w: f64, h: f64,
                      radius: f64, t: &Theme) {
    markhor_render::stroke_rounded(ctx, x + 1.0, y + 1.0,
        (w - 2.0).max(0.0), (h - 2.0).max(0.0), radius,
        t.colors.c(&t.colors.accent), 2.0);
}

/// R238 global menu/popup card paint: one fill and
/// border. Context menus (appkit), panel dropdowns and
/// the Dock label card each hand-painted menu_background
/// at popup alpha with a border 0.5 stroke ON the card
/// rect (half the 1px outside the fill, cf R217 cards).
/// One draw_popup_card: fill at the caller's radius,
/// stroke inset 0.5px inside the card.
/// R292 global popup translucency: surface 0.94 with a
/// compositor, opaque without (comp-off alpha paints
/// black where nothing blends); border one alpha
/// (appkit cards 0.5, WM switcher/MC cards 0.8).
pub const POPUP_SURFACE_ALPHA: f64 = 0.94;
pub const POPUP_BORDER_ALPHA: f64 = 0.65;
pub fn popup_surface_alpha(comp_on: bool) -> f64 {
    if comp_on { POPUP_SURFACE_ALPHA } else { 1.0 }
}

pub fn draw_popup_card(ctx: &cairo::Context, x: f64, y: f64, w: f64, h: f64,
                       radius: f64, alpha: f64, t: &Theme) {
    markhor_render::fill_rounded(ctx, x, y, w, h, radius,
        t.colors.c(&t.colors.menu_background).with_alpha(alpha));
    markhor_render::stroke_rounded(ctx, x + 0.5, y + 0.5,
        (w - 1.0).max(0.0), (h - 1.0).max(0.0), radius,
        t.colors.c(&t.colors.border).with_alpha(0.5), 1.0);
}

/// R237 global column header + sort indicator: one
/// table header. Files painted its list header twice
/// (scene + legacy painters, small Semibold secondary
/// with a " \u{2191}"/" \u{2193}" suffix and a literal
/// 0.6 hairline); Activity's header had the same style
/// but no sort arrow at all, so the sorted column was
/// invisible in the table. One draw_column_header
/// (sorted = Some(asc)) and the header rule is the
/// R227 hairline.
pub fn sort_arrow(sorted: Option<bool>) -> &'static str {
    match sorted { Some(true) => " \u{2191}", Some(false) => " \u{2193}", None => "" }
}
pub fn draw_column_header(ctx: &cairo::Context, x: f64, y: f64, max_w: f64,
                          label: &str, sorted: Option<bool>,
                          m: &Metrics, t: &Theme) {
    let text = format!("{}{}", label, sort_arrow(sorted));
    markhor_render::draw_text_box_vcenter(ctx, x, y, max_w.max(0.0), 24.0,
        &m.font_family, m.small_font_size, markhor_render::Weight::Semibold,
        t.colors.c(&t.colors.text_secondary), &text, false);
}

/// R236 global tab label, close and new-tab glyphs:
/// one tab type. Files tabs were caption size, active
/// Semibold primary / inactive Normal secondary, close
/// caption; Terminal tabs small Normal primary for
/// every tab (active told only by the pill), close
/// small secondary, new-tab plus at font+5 primary.
/// One set: small size, active Semibold primary,
/// inactive Normal secondary, close follows the label
/// ink, plus Semibold secondary at body size.
pub fn draw_tab_label(ctx: &cairo::Context, x: f64, y: f64, max_w: f64,
                      h: f64, label: &str, active: bool,
                      m: &Metrics, t: &Theme) {
    markhor_render::draw_text_box_vcenter(ctx, x, y, max_w.max(0.0), h,
        &m.font_family, m.small_font_size,
        if active { markhor_render::Weight::Semibold }
        else { markhor_render::Weight::Normal },
        t.colors.c(if active { &t.colors.text } else { &t.colors.text_secondary }),
        label, false);
}
pub fn draw_tab_close(ctx: &cairo::Context, x: f64, y: f64, w: f64, h: f64,
                      active: bool, m: &Metrics, t: &Theme) {
    markhor_render::draw_text_box_vcenter(ctx, x, y, w, h, &m.font_family,
        m.small_font_size, markhor_render::Weight::Normal,
        t.colors.c(if active { &t.colors.text } else { &t.colors.text_secondary }),
        "\u{00d7}", true);
}
pub fn draw_tab_new_glyph(ctx: &cairo::Context, x: f64, y: f64, w: f64,
                          h: f64, glyph: &str, m: &Metrics, t: &Theme) {
    markhor_render::draw_text_box_vcenter(ctx, x, y, w, h, &m.font_family,
        m.font_size, markhor_render::Weight::Semibold,
        t.colors.c(&t.colors.text_secondary), glyph, true);
}

/// R235 global breadcrumb label + chevron: one path
/// hierarchy. Files crumbs were Semibold with ancestor
/// secondary / current primary ink and a secondary 0.7
/// chevron; the open/save panel crumbs were Normal
/// primary ink for every segment, so the same path read
/// flat there and hierarchical in Files. One painter
/// pair: Semibold, current = primary, ancestor =
/// secondary, chevron secondary.
pub fn draw_crumb_label(ctx: &cairo::Context, x: f64, y: f64, max_w: f64,
                        h: f64, label: &str, current: bool,
                        m: &Metrics, t: &Theme) {
    let ink = if current { t.colors.c(&t.colors.text) }
              else { t.colors.c(&t.colors.text_secondary) };
    markhor_render::draw_text_box_vcenter(ctx, x, y, max_w.max(0.0), h,
        &m.font_family, m.font_size, markhor_render::Weight::Semibold,
        ink, label, false);
}
pub fn draw_crumb_chevron(ctx: &cairo::Context, x: f64, y: f64, h: f64,
                          m: &Metrics, t: &Theme) {
    markhor_render::draw_text_box_vcenter(ctx, x, y, 10.0, h,
        &m.font_family, m.font_size, markhor_render::Weight::Normal,
        t.colors.c(&t.colors.text_secondary).with_alpha(0.7),
        "\u{203a}", true);
}

/// R234 global modal card geometry + scrim. Music
/// playlist and Player URL modals duplicated the same
/// card maths (pad 20, title +16, field +56, footer
/// ch-52, scrim literal black 0.35) while render's
/// SCRIM token (0.32) sat unused by every modal —
/// Files progress/dialog and Store confirm also
/// painted literal 0.35. One modal_geom for the card,
/// paint_scrim for the dim.
pub const MODAL_PAD: i32 = 20;
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModalGeom {
    pub cx: i32, pub cy: i32, pub cw: i32, pub ch: i32,
    pub title_y: i32, pub field_y: i32, pub footer_y: i32,
}
pub fn modal_geom(w: i32, h: i32, want_w: i32, min_w: i32, ch: i32) -> ModalGeom {
    let cw = want_w.min(w - 32).max(min_w.min(w.max(0)));
    let cx = ((w - cw) / 2).max(0);
    let cy = ((h - ch) / 2).max(0);
    ModalGeom { cx, cy, cw, ch, title_y: cy + 16, field_y: cy + 56,
                footer_y: cy + ch - 52 }
}

/// R233 global status line: one footer status style.
/// Footer status was hand-painted small Normal
/// secondary at h-24 (Calendar, Clock, Calculator),
/// h-26 (Activity), and inside the Print sheet — same
/// line, drifting baseline. One draw_status_line
/// (boxed, ellipsises) and STATUS_LINE_BOTTOM (24)
/// for the window-footer baseline.
pub const STATUS_LINE_BOTTOM: i32 = 24;
pub fn draw_status_line(ctx: &cairo::Context, x: f64, y: f64, max_w: f64,
                        text: &str, m: &Metrics, t: &Theme) {
    if text.is_empty() { return; }
    markhor_render::draw_text_box(ctx, x, y, max_w.max(0.0), &m.font_family,
        m.small_font_size, markhor_render::Weight::Normal,
        t.colors.c(&t.colors.text_secondary), text, false);
}

/// R232 global form labels: side and top, one style
/// each. Side labels (Calendar/Contacts editors) were
/// hand-painted body Normal secondary vcentred in a
/// literal 28px box in Calendar but field_height in
/// Contacts; top labels (Mail account/compose) small
/// Semibold secondary. One pair of painters: side =
/// body Normal secondary centred on the field height,
/// top = small Semibold secondary (section-header
/// style) boxed to the field width.
pub fn draw_form_label_side(ctx: &cairo::Context, x: f64, y: f64,
                            max_w: f64, label: &str, m: &Metrics, t: &Theme) {
    markhor_render::draw_text_box_vcenter(ctx, x, y, max_w.max(0.0),
        m.field_height as f64, &m.font_family, m.font_size,
        markhor_render::Weight::Normal,
        t.colors.c(&t.colors.text_secondary), label, false);
}
pub fn draw_form_label_top(ctx: &cairo::Context, x: f64, y: f64,
                           max_w: f64, label: &str, m: &Metrics, t: &Theme) {
    draw_section_header(ctx, x, y, max_w, label, m, t);
}

/// R231 global sidebar count + count badge: one count
/// system. Sidebar counts were plain small secondary
/// text centred in drifting 32/34/40px boxes (Calendar,
/// Contacts, Notes, Mail) while Store alone painted an
/// accent pill (accent ink on accent 0.18 wash, ~4.3:1).
/// Plain counts now right-align on one edge via
/// draw_sidebar_count; the pill is draw_count_badge
/// (20px, min 22, accent wash, primary ink so it reads
/// at small size) returning its width.
pub const COUNT_BADGE_H: f64 = 20.0;
pub fn count_badge_w(text_w: f64) -> f64 { (text_w + 14.0).max(22.0) }
pub fn draw_sidebar_count(ctx: &cairo::Context, right_x: f64, y: f64,
                          row_h: f64, count: usize, m: &Metrics, t: &Theme) {
    let label = count.to_string();
    let (tw, _) = markhor_render::text_size(ctx, &m.font_family,
        m.small_font_size, markhor_render::Weight::Normal, &label);
    markhor_render::draw_text_box_vcenter(ctx, right_x - tw, y, tw, row_h,
        &m.font_family, m.small_font_size, markhor_render::Weight::Normal,
        t.colors.c(&t.colors.text_secondary), &label, false);
}
pub fn draw_count_badge(ctx: &cairo::Context, right_x: f64, cy: f64,
                        count: usize, m: &Metrics, t: &Theme) -> f64 {
    let label = count.to_string();
    let (tw, _) = markhor_render::text_size(ctx, &m.font_family,
        m.small_font_size, markhor_render::Weight::Semibold, &label);
    let bw = count_badge_w(tw);
    markhor_render::fill_rounded(ctx, right_x - bw, cy - COUNT_BADGE_H / 2.0,
        bw, COUNT_BADGE_H, COUNT_BADGE_H / 2.0,
        t.colors.c(&t.colors.accent).with_alpha(0.18));
    markhor_render::draw_text_box_vcenter(ctx, right_x - bw,
        cy - COUNT_BADGE_H / 2.0, bw, COUNT_BADGE_H, &m.font_family,
        m.small_font_size, markhor_render::Weight::Semibold,
        t.colors.c(&t.colors.text), &label, true);
    bw
}

/// R230 global avatar initials disc: one type scale.
/// Initials sizing drifted per surface — Contacts list
/// caption (10) on a 32px disc, detail title (18) on
/// 56px, Settings sidebar heading+4 (17) bold on 40px,
/// Settings Users body (13) semibold on 48px, login
/// 0.40x size semibold. One disc painter: font is
/// 0.40 of diameter for one initial (matching login),
/// 0.34 for two, semibold, centred in the disc.
pub fn avatar_initials_font(diameter: f64, initials: &str) -> f64 {
    let n = initials.chars().count();
    diameter.max(0.0) * if n >= 2 { 0.34 } else { 0.40 }
}
pub fn draw_initials_disc(ctx: &cairo::Context, cx: f64, cy: f64,
                          diameter: f64, initials: &str,
                          fill: Rgba, ink: Rgba, m: &Metrics) {
    let d = diameter.max(0.0);
    ctx.new_path();
    ctx.arc(cx, cy, d / 2.0, 0.0, std::f64::consts::TAU);
    markhor_render::set(ctx, fill);
    let _ = ctx.fill();
    markhor_render::draw_text_box_vcenter(ctx, cx - d / 2.0, cy - d / 2.0,
        d, d, &m.font_family, avatar_initials_font(d, initials),
        markhor_render::Weight::Semibold, ink, initials, true);
}

/// R229 global error ink: one red that reads on both
/// themes. Error text hard-coded the dark-mode red
/// #ff453a (Music "Cannot play" + no-backend, Podcasts
/// no-backend, VoiceMemos no-microphone) at 3.4:1 on a
/// light surface, and Files used #ff3b30 (3.6:1) — both
/// under 4.5:1 for small text. One error_ink picked by
/// surface luminance: #d70015 on light (5.4:1 on white),
/// #ff6961 on dark (6.0:1 on #1c1c1e). Recording red
/// stays the conventional indicator colour.
pub fn error_ink(t: &Theme) -> Rgba {
    if markhor_theme::contrast_ratio(&t.colors.surface, "#ffffff") < 2.0 {
        Rgba::rgb("#d70015")
    } else {
        Rgba::rgb("#ff6961")
    }
}

/// R228 global section header: one style, Title Case.
/// Sidebar/group headers were hand-painted at 33 sites
/// (small semibold secondary, mostly boxed) and casing
/// drifted — Podcasts "LIBRARY", Screenshot "OPTIONS" /
/// "SAVE TO", Widgets "UP NEXT" against Title Case
/// everywhere else (macOS sidebar style). One painter,
/// boxed so a long header ellipsises instead of
/// painting past its pane; all-caps labels normalised
/// to Title Case at adoption.
pub fn draw_section_header(ctx: &cairo::Context, x: f64, y: f64, max_w: f64,
                           label: &str, m: &Metrics, t: &Theme) {
    markhor_render::draw_text_box(ctx, x, y, max_w.max(0.0), &m.font_family,
        m.small_font_size, markhor_render::Weight::Semibold,
        t.colors.c(&t.colors.text_secondary), label, false);
}

/// R227 global hairline separator: one alpha for every
/// 1px divider. Hairlines drifted per surface — Settings
/// grouped rows border 0.45, panel edge 0.5, Mail header
/// 0.6, Music/Store bar tops and menu separators 0.7,
/// Podcasts bar top full border — so the same divide
/// read heavier in one app than its neighbour. One
/// HAIRLINE_ALPHA, horizontal and vertical painters;
/// negative lengths paint nothing.
pub const HAIRLINE_ALPHA: f64 = 0.6;
/// R289 global inset separator geometry: (x, w) for a
/// hairline inset from both edges, clamped so a narrow
/// card/menu never inverts the line (menu, Settings card
/// rows and Activity table each did x+inset / w-2*inset
/// by hand, Settings with a magic cw-44).
pub fn separator_geom(x: f64, w: f64, inset: f64) -> (f64, f64) {
    let inset = inset.clamp(0.0, (w / 2.0).max(0.0));
    (x + inset, (w - 2.0 * inset).max(0.0))
}
pub fn draw_separator_inset(ctx: &cairo::Context, x: f64, y: f64, w: f64, inset: f64, t: &Theme) {
    let (sx, sw) = separator_geom(x, w, inset);
    draw_hairline_h(ctx, sx, y, sw, t);
}

pub fn draw_hairline_h(ctx: &cairo::Context, x: f64, y: f64, w: f64, t: &Theme) {
    if w <= 0.0 { return; }
    markhor_render::set(ctx, t.colors.c(&t.colors.border).with_alpha(HAIRLINE_ALPHA));
    ctx.rectangle(x, y, w, 1.0);
    let _ = ctx.fill();
}
pub fn draw_hairline_v(ctx: &cairo::Context, x: f64, y: f64, h: f64, t: &Theme) {
    if h <= 0.0 { return; }
    markhor_render::set(ctx, t.colors.c(&t.colors.border).with_alpha(HAIRLINE_ALPHA));
    ctx.rectangle(x, y, 1.0, h);
    let _ = ctx.fill();
}

/// R226 global progress bar: one height, track and fill.
/// Bars were hand-painted per app — Clock timer 6px pill
/// track border 0.6, Files copy 8px radius_xs with an
/// 8px minimum fill (0% already read as started),
/// Podcasts download/seek and Music seek 6px radius_xs
/// track border 0.5, Podcasts download frac unclamped.
/// One bar: PROGRESS_BAR_H pill, border track at
/// PROGRESS_TRACK_ALPHA, accent fill clamped to the
/// track; zero paints no fill, any progress paints at
/// least a pill dot so started work is visible.
pub const PROGRESS_BAR_H: f64 = 6.0;
pub const PROGRESS_TRACK_ALPHA: f64 = 0.55;
pub fn progress_fill_w(w: f64, frac: f64) -> f64 {
    let w = w.max(0.0);
    let f = if frac.is_finite() { frac.clamp(0.0, 1.0) } else { 0.0 };
    if f <= 0.0 { 0.0 } else { (w * f).max(PROGRESS_BAR_H).min(w) }
}
pub fn draw_progress_bar(ctx: &cairo::Context, x: f64, y: f64, w: f64,
                         frac: f64, t: &Theme) {
    let w = w.max(0.0);
    markhor_render::fill_rounded(ctx, x, y, w, PROGRESS_BAR_H,
        PROGRESS_BAR_H / 2.0,
        t.colors.c(&t.colors.border).with_alpha(PROGRESS_TRACK_ALPHA));
    let fw = progress_fill_w(w, frac);
    if fw > 0.0 {
        markhor_render::fill_rounded(ctx, x, y, fw, PROGRESS_BAR_H,
            PROGRESS_BAR_H / 2.0, t.colors.c(&t.colors.accent));
    }
}

/// R217 global card paint: one fill, border and radius
/// for floating cards. Cards were hand-painted per app:
/// surface fill with full border (sheets, picker, Music,
/// Player), background fill with 0.6 border (Maps veil),
/// radius_lg instead of card_radius (Store preview) —
/// and every stroke sat ON the card rect, so half the
/// 1px border painted outside the fill edge. One card:
/// surface fill at card_radius, border stroke inset
/// 0.5px so it lands inside the card. Translucent
/// popup cards pass their alpha fill via draw_card_fill.
pub fn draw_card(ctx: &cairo::Context, x: f64, y: f64, w: f64, h: f64,
                 m: &Metrics, t: &Theme) {
    draw_card_fill(ctx, x, y, w, h, t.colors.c(&t.colors.surface), m, t);
}

pub fn draw_card_fill(ctx: &cairo::Context, x: f64, y: f64, w: f64, h: f64,
                      fill: Rgba, m: &Metrics, t: &Theme) {
    markhor_render::fill_rounded(ctx, x, y, w, h, m.card_radius, fill);
    markhor_render::stroke_rounded(ctx, x + 0.5, y + 0.5,
        (w - 1.0).max(0.0), (h - 1.0).max(0.0), m.card_radius,
        t.colors.c(&t.colors.border), 1.0);
}

/// R216 global toolbar button row geometry: one gap,
/// top and total for header toolbars. The toolbar_gap
/// (12) / toolbar_padding (16) tokens existed but only
/// Files used them — Music header buttons sat 8px apart
/// at literal y=12, Preview tool row used spacing_sm
/// gaps ending 10px from the edge, Player header row
/// hard-coded 8px gaps — so the same toolbar rhythm
/// changed per app and ignored the Settings toolbar
/// sliders. One geometry from the tokens; compact icon
/// toolbars (Photos viewer, Player transport bar) keep
/// their denser spacing_sm rhythm by design.
pub fn toolbar_gap(m: &Metrics) -> i32 { m.toolbar_gap.max(0) }
pub fn toolbar_top(m: &Metrics) -> i32 { m.spacing_md.max(0) }
pub fn toolbar_padding(m: &Metrics) -> i32 { m.toolbar_padding.max(0) }

pub fn toolbar_row_total(widths: &[i32], m: &Metrics) -> i32 {
    let sum: i32 = widths.iter().map(|w| (*w).max(0)).sum();
    sum + toolbar_gap(m) * (widths.len() as i32 - 1).max(0)
}

/// Left edges for a toolbar row ending at `right_edge`.
pub fn toolbar_row_xs(widths: &[i32], right_edge: i32, m: &Metrics) -> Vec<i32> {
    let mut x = right_edge - toolbar_row_total(widths, m);
    let mut xs = Vec::with_capacity(widths.len());
    for w in widths {
        xs.push(x);
        x += (*w).max(0) + toolbar_gap(m);
    }
    xs
}

pub fn bounded_button_row(widths: &[i32], avail_w: i32, m: &Metrics) -> Vec<i32> {
    bounded_button_row_gap(widths, avail_w, m.spacing_sm, m)
}

/// v0.0.177: bounded_button_row with a caller-chosen
/// gap token — compact rows (the Calendar segmented
/// control, spacing_xs between segments) cannot use
/// the spacing_sm gap without changing their default
/// geometry. Same invariants with `gap` in place of
/// spacing_sm.
pub fn bounded_button_row_gap(widths: &[i32], avail_w: i32, gap: i32, m: &Metrics) -> Vec<i32> {
    let n = widths.len();
    if n == 0 {
        return Vec::new();
    }
    let gap = gap.max(0);
    let gaps = gap * (n as i32 - 1);
    let avail = avail_w.max(0);
    let room = (avail - gaps).max(0);
    let natural: Vec<i32> = widths.iter().map(|w| (*w).max(0)).collect();
    let total: i32 = natural.iter().sum();
    if total <= room {
        return natural;
    }
    if room == 0 || total == 0 {
        return vec![0; n];
    }
    // Proportional shrink, floored; the rounding
    // remainder goes to the widest buttons first so
    // the row fills the pane exactly.
    let mut out: Vec<i32> = natural
        .iter()
        .map(|w| (*w as i64 * room as i64 / total as i64) as i32)
        .collect();
    let mut rem = room - out.iter().sum::<i32>();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(natural[i]));
    let mut k = 0;
    while rem > 0 {
        out[order[k % n]] += 1;
        rem -= 1;
        k += 1;
    }
    // Hold the button_min_width floor while affordable:
    // raise sub-floor buttons, taking the excess from
    // the currently widest button above the floor.
    let floor = m.button_min_width.max(0);
    if floor > 0 && floor * n as i32 <= room {
        loop {
            let Some(i) = (0..n).find(|&i| out[i] < floor) else { break };
            let need = floor - out[i];
            let Some(j) = (0..n)
                .filter(|&j| j != i && out[j] > floor)
                .max_by_key(|&j| out[j])
            else {
                break;
            };
            let take = need.min(out[j] - floor);
            out[i] += take;
            out[j] -= take;
        }
    }
    out
}

/// v0.0.20: keyboard focus ring overlay — drawn after an app's
/// controls, around the Tab-focused hit rect, inset by the
/// focus_ring_inset token at focus_ring_width in the accent.
/// Lets apps that draw plain button()/rows show traversal focus
/// without switching every control to button_state.
/// R202 global focus-ring geometry: ONE ring rect for
/// every focused control. button_state/text_field_state
/// used to stroke at the control rect while the
/// draw_focus_ring overlay stroked focus_ring_inset px
/// outside it, so Tab focus in apps using both (Music,
/// Photos, Podcasts, Weather, Contacts, Player,
/// Reminders, Activity) showed TWO offset rings, and
/// apps using only one disagreed on where focus sits.
/// All paths now expand by the same inset; a double
/// draw coincides exactly and reads as one ring.
/// Pure: (x, y, w, h, radius) for a control rect.
pub fn focus_ring_geom(x: f64, y: f64, w: f64, h: f64, m: &Metrics) -> (f64, f64, f64, f64, f64) {
    focus_ring_geom_r(x, y, w, h, m.control_radius, m)
}

/// focus_ring_geom for controls whose own corner radius
/// is not control_radius (Calculator keys radius_xl,
/// Clock toggle pill, selection-radius rows): the ring
/// keeps the control's shape, expanded by the inset.
pub fn focus_ring_geom_r(x: f64, y: f64, w: f64, h: f64, radius: f64, m: &Metrics) -> (f64, f64, f64, f64, f64) {
    let i = (m.focus_ring_inset.max(0)) as f64;
    (x - i, y - i, w + 2.0 * i, h + 2.0 * i, radius.max(0.0) + i)
}

pub fn draw_focus_ring(ctx: &cairo::Context, hits: &Hits, focused: Option<&str>, m: &Metrics, t: &Theme) {
    let Some(action) = focused else { return };
    let Some((x, y, w, h)) = hits.rect(action) else { return };
    let (x, y, w, h, r) = focus_ring_geom(x as f64, y as f64, w as f64, h as f64, m);
    stroke_focus_ring(ctx, x, y, w, h, r, m, t);
}

/// Phase 6 §3.4 focus ring: focus_ring_width (3) accent at
/// 50% alpha with a 1 px solid accent edge, radius =
/// control radius + focus_ring_inset (callers pass the
/// already-expanded rect/radius). Always drawn when a
/// control holds keyboard focus — never hover-only.
#[allow(clippy::too_many_arguments)]
pub fn stroke_focus_ring(
    ctx: &cairo::Context,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    radius: f64,
    m: &Metrics,
    t: &Theme,
) {
    let accent = t.colors.c(&t.colors.accent);
    markhor_render::stroke_rounded(
        ctx, x, y, w, h, radius,
        accent.with_alpha(0.5),
        m.focus_ring_width,
    );
    markhor_render::stroke_rounded(ctx, x, y, w, h, radius, accent, 1.0);
}

/// R203 global hover/pressed wash: one selection-wash
/// strength for every unselected row / icon button.
/// Sites had drifted: Store rows 0.18, Store/Preview
/// sidebar+thumbs 0.20 hover / 0.35 pressed, Clock rows
/// 0.25, Clock remove + Calculator history 0.30 (0.45
/// pressed), Photos toolbar hover 0.55 — stronger than
/// a SELECTED sidebar row (0.40), so hover read as
/// selection. Hover must stay visibly below selection,
/// pressed between the two. Pure decision + colour.
pub const HOVER_WASH_ALPHA: f64 = 0.20;
pub const PRESSED_WASH_ALPHA: f64 = 0.35;

/// R206: the one selected-row wash. Selected sidebar/row/
/// tile fills had drifted 0.30 (open-panel sidebar) /
/// 0.35 (Store rows, Files grid+strip, Launcher, sheets,
/// Calendar date, Reminders row) / 0.40 (most sidebars) /
/// 0.45 (Fonts, Preview, Reminders tiles, Weather hourly,
/// VoiceMemos, Files chips) — selection strength changed
/// per app, and 0.35 sat ON the pressed wash (R203), so a
/// pressed unselected row matched a selected one. One
/// strength, above pressed, below filled accent. Text
/// selection (0.45 in editors) is a different surface and
/// keeps its own value.
pub const SELECTED_WASH_ALPHA: f64 = 0.40;

/// R225: text-selection band alpha (editors + Store
/// search field) — deliberately above the selected-row
/// wash so selected text reads stronger than a selected
/// row; was a literal 0.45 in six places.
pub const TEXT_SELECTION_ALPHA: f64 = 0.45;

/// R215 global sidebar row geometry: one bubble inset
/// and label inset for every sidebar. Selected bubbles
/// were hand-placed per app (x=8 / width sidebar-16 /
/// height a literal 32 in Music+Photos, list_row_height
/// in Files, list_row_height-4 in Fonts) and labels sat
/// at x=16 (Fonts), 18 (Weather) or 20 (Music/Photos),
/// so the same sidebar row aligned differently per app
/// and ignored the sidebar_row_height / spacing tokens
/// at large text. One geometry: bubble inset spacing_sm,
/// label inset selection_padding_x inside the bubble
/// (aligns with the x=16 section headings), selected
/// wash + selection_radius. Callers keep their row
/// height/pitch and hit actions; heights that were a
/// literal 32 now pass m.sidebar_row_height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SidebarRowGeom {
    pub bubble_x: f64,
    pub bubble_y: f64,
    pub bubble_w: f64,
    pub bubble_h: f64,
    pub label_x: f64,
}

pub fn sidebar_row_geom(sidebar_w: i32, y: i32, h: i32, m: &Metrics) -> SidebarRowGeom {
    let inset = m.spacing_sm.max(0) as f64;
    SidebarRowGeom {
        bubble_x: inset,
        bubble_y: y as f64,
        bubble_w: (sidebar_w as f64 - 2.0 * inset).max(0.0),
        bubble_h: h.max(0) as f64,
        label_x: inset + m.selection_padding_x.max(0) as f64,
    }
}

pub fn draw_sidebar_row_bubble(
    ctx: &cairo::Context, sidebar_w: i32, y: i32, h: i32,
    m: &Metrics, t: &Theme,
) -> SidebarRowGeom {
    let g = sidebar_row_geom(sidebar_w, y, h, m);
    markhor_render::fill_rounded(ctx, g.bubble_x, g.bubble_y,
        g.bubble_w, g.bubble_h, m.selection_radius,
        t.colors.c(&t.colors.selection).with_alpha(SELECTED_WASH_ALPHA));
    g
}

pub fn hover_wash_alpha(state: ControlState) -> Option<f64> {
    if state.disabled {
        None
    } else if state.pressed {
        Some(PRESSED_WASH_ALPHA)
    } else if state.hovered {
        Some(HOVER_WASH_ALPHA)
    } else {
        None
    }
}

pub fn hover_wash(state: ControlState, t: &Theme) -> Option<Rgba> {
    hover_wash_alpha(state)
        .map(|a| t.colors.c(&t.colors.selection).with_alpha(a))
}

fn tint(base: Rgba, over: Rgba, alpha: f64) -> Rgba {
    Rgba(
        base.0 + (over.0 - base.0) * alpha,
        base.1 + (over.1 - base.1) * alpha,
        base.2 + (over.2 - base.2) * alpha,
        base.3,
    )
}

/// v0.0.49: measured button width for a label — the label's
/// real ink width at the base font size plus the
/// row_padding_x insets button_state ellipsises inside and a
/// spacing_xs breathing margin. Callers that sized buttons
/// from guessed literals shipped ellipsised labels
/// ("Mo...", "Clear Pi...", "Thumb...") because Inter at the
/// base size is wider than the guesses; sizing from the
/// measured label keeps every label fully visible at any
/// font size / text scale, token-driven.
/// R209 global dialog buttons: one equal width per row,
/// 92px floor. Rows had drifted: Alert measured unequal
/// with an 84 floor, Colour/Print sheets fixed 92/92,
/// picker Cancel 88 / Done 92 / Clear 80, Calendar editor
/// Save 92 / Cancel+Delete 100 — the default button
/// changed size per dialog and pairs sat lopsided.
/// dialog_button_widths returns the SAME width for every
/// label in the row: max(92, widest measured label), so
/// large text grows the whole row evenly.
pub const DIALOG_BUTTON_MIN_W: i32 = 92;

pub fn dialog_button_widths(ctx: &cairo::Context, labels: &[&str], m: &Metrics) -> Vec<i32> {
    let w = labels.iter()
        .map(|l| button_width(ctx, l, m))
        .max()
        .unwrap_or(0)
        .max(DIALOG_BUTTON_MIN_W);
    vec![w; labels.len()]
}

pub fn button_width(ctx: &cairo::Context, label: &str, m: &Metrics) -> i32 {
    button_width_inset(ctx, label, m, m.row_padding_x)
}

/// v0.0.85: button_width with a caller-chosen label inset
/// token. Compact toolbar rows (Calculator's memory row:
/// six labels across the 320 px pad) cannot afford the
/// row_padding_x inset on every button — measured labels
/// plus 2x10 px insets overflow the pad — so they pass the
/// selection_padding_x token instead and pair this with
/// button_state_inset so sizing and ellipsising agree. No
/// spacing_xs breathing margin: compact rows lay out with
/// explicit gaps between buttons, and the margin on top of
/// the gaps made six measured widths sum to the whole pad
/// with zero gap left (buttons touching).
pub fn button_width_inset(ctx: &cairo::Context, label: &str, m: &Metrics, inset: i32) -> i32 {
    let (tw, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, label);
    tw.ceil() as i32 + 2 * inset.max(0)
}

pub fn button(
    ctx: &cairo::Context,
    hits: &mut Hits,
    x: i32,
    y: i32,
    w: i32,
    label: &str,
    active: bool,
    action: &str,
    m: &Metrics,
    t: &Theme,
) {
    button_state(ctx, hits, x, y, w, label, active, action, ControlState::default(), m, t);
}

/// v0.0.19: button with macOS control states. Hover lightens/
/// darkens by the hover tint token, pressed by the pressed
/// token, disabled fades by disabled_alpha (and registers a
/// disabled hit so it can never activate), focused draws the
/// accent focus ring at focus_ring_width. Geometry/radius are
/// tokens (button_height / control_radius).
#[allow(clippy::too_many_arguments)]
pub fn button_state(
    ctx: &cairo::Context,
    hits: &mut Hits,
    x: i32,
    y: i32,
    w: i32,
    label: &str,
    active: bool,
    action: &str,
    state: ControlState,
    m: &Metrics,
    t: &Theme,
) {
    button_state_inset(ctx, hits, x, y, w, label, active, action, state, m, t, m.row_padding_x)
}

/// v0.0.85: button_state with a caller-chosen label inset
/// token (see button_width_inset). The label ellipsises
/// inside `inset` on both sides; everything else — states,
/// tokens, hit rect — is button_state's.
#[allow(clippy::too_many_arguments)]
/// v0.0.160: label inset for a button of width `w`
/// whose label measures `label_w`: the token inset,
/// shrunk just enough for the label to fit whole
/// when the button itself is wide enough. Pure.
pub fn button_label_pad(w: i32, label_w: f64, inset: i32) -> f64 {
    let room = ((w as f64 - label_w) / 2.0).floor().max(0.0);
    (inset.max(0) as f64).min(room)
}

/// R219: label style for a button — glyph-only labels
/// get the heading size semibold (icon optical size),
/// text labels body size normal. Pure.
pub fn button_label_style(label: &str, m: &Metrics)
    -> (f64, markhor_render::Weight) {
    let mut chars = label.chars();
    let glyph = match (chars.next(), chars.next()) {
        (Some(c), None) => !c.is_alphanumeric(),
        _ => false,
    };
    if glyph {
        (m.heading_font_size, markhor_render::Weight::Semibold)
    } else {
        (m.font_size, markhor_render::Weight::Normal)
    }
}

pub fn button_state_inset(
    ctx: &cairo::Context,
    hits: &mut Hits,
    x: i32,
    y: i32,
    w: i32,
    label: &str,
    active: bool,
    action: &str,
    state: ControlState,
    m: &Metrics,
    t: &Theme,
    inset: i32,
) {
    let h = m.button_height as f64;
    let (mut bg, mut fg) = if active {
        // White ink on a minimally deepened accent
        // (filled_pair) — raw dark blue + readable_on gave
        // black text (owner screenshot 2026-12-21).
        t.colors.accent_pair()
    } else {
        (t.colors.c(&t.colors.surface), t.colors.c(&t.colors.text))
    };
    // Hover/pressed on a filled button DARKEN it (macOS);
    // tinting toward the text colour lightened the blue in
    // dark mode and ate the white ink's contrast.
    let ink = if active { markhor_theme::Rgba(0.0, 0.0, 0.0, 1.0) }
              else { t.colors.c(&t.colors.text) };
    if !state.disabled {
        if state.pressed {
            bg = tint(bg, ink, m.pressed_tint_alpha);
        } else if state.hovered {
            bg = tint(bg, ink, m.hover_tint_alpha);
        }
    } else {
        bg = bg.with_alpha(m.disabled_alpha);
        fg = fg.with_alpha(m.disabled_alpha);
    }
    markhor_render::fill_rounded(ctx, x as f64, y as f64, w as f64, h, m.control_radius, bg);
    if !active {
        // Borderless-control fix (round-2 audit): a surface
        // fill on a surface pane left buttons as floating
        // text (Music/Weather/Player toolbars). A hairline
        // border defines the control in both themes without
        // making it fancy; filled/active buttons need none.
        let ba = if state.disabled { m.disabled_alpha } else { 0.55 };
        markhor_render::stroke_rounded(ctx, x as f64 + 0.5, y as f64 + 0.5,
            (w as f64 - 1.0).max(0.0), (h - 1.0).max(0.0), m.control_radius,
            t.colors.c(&t.colors.border).with_alpha(ba), 1.0);
    }
    if state.focused && !state.disabled {
        let (rx, ry, rw, rh, rr) = focus_ring_geom(x as f64, y as f64, w as f64, h, m);
        stroke_focus_ring(ctx, rx, ry, rw, rh, rr, m, t);
    }
    // v0.0.31: label at the base text size (11 default),
    // ink-centred, ellipsised inside the inset (row_padding_x
    // by default) so it never touches the button border.
    // v0.0.160: the inset yields to a measured label
    // that fits the button but not the inset box
    // (stepper glyphs / Done at font_size 17
    // ellipsised to an ellipsis in a wide-enough
    // button); labels that fit the inset box are
    // untouched.
    // R219 global button icons: glyph-only buttons
    // (‹ › + − × ⟲ ⟳ steppers/zoom/nav in Maps, Photos,
    // Preview, Settings, sheets, Store) painted their
    // glyph at body size/weight, so the icon read as a
    // stray character in a wide button. One optical
    // size: heading size, semibold — text labels keep
    // body size/weight.
    let (label_size, label_weight) = button_label_style(label, m);
    let label_w = markhor_render::text_size(ctx, &m.font_family, label_size,
        label_weight, label).0;
    let pad = button_label_pad(w, label_w, inset);
    markhor_render::draw_text_box_vcenter(ctx, x as f64 + pad, y as f64, (w as f64 - 2.0 * pad).max(0.0), h, &m.font_family, label_size, label_weight, fg, label, true);
    if state.disabled {
        hits.push_disabled(x, y, w, m.button_height, action);
    } else {
        hits.push(x, y, w, m.button_height, action);
    }
}

/// v0.0.64 volume slider math: x within the track maps to
/// 0..100 (rounded), clamped past either end. Pure.
pub fn volume_at_x(x: i32, sx: i32, w: i32) -> i32 {
    (((x - sx) as f64 / w.max(1) as f64).clamp(0.0, 1.0) * 100.0).round() as i32
}

/// v0.0.64 macOS-style volume slider: accent-filled track +
/// knob, width from the volume_slider_width token, hit rect
/// button_height tall with action "volume" (Slider cursor).
/// The caller owns drag state: press/motion preview the
/// value, release commits once (seek/EQ drag pattern).
/// R211 global switch: one size, one colour pair.
/// Switches had drifted: Settings 38x22 knob 18, off =
/// text_secondary 0.4, on = accent; Clock alarm 46x24
/// knob 20, off = border, on = hard-coded green
/// #30d158; Calendar all-day + Control header 44x24,
/// off = border (0.7 in Control), on = accent. Same
/// control, three sizes and two on-colours. One
/// 44x24 pill, knob inset 2, off = border, on =
/// accent, track colour eased by `frac` (0 off, 1 on)
/// so Settings' animation keeps working; hover/
/// pressed tint like other controls, disabled fades
/// by disabled_alpha.
pub const SWITCH_W: i32 = 44;
pub const SWITCH_H: i32 = 24;

pub fn switch_track_color(frac: f64, state: ControlState, m: &Metrics, t: &Theme) -> Rgba {
    let f = frac.clamp(0.0, 1.0);
    let off = t.colors.c(&t.colors.border);
    let on = t.colors.c(&t.colors.accent);
    let mut col = Rgba(
        off.0 + (on.0 - off.0) * f,
        off.1 + (on.1 - off.1) * f,
        off.2 + (on.2 - off.2) * f,
        off.3 + (on.3 - off.3) * f);
    if !state.disabled {
        if state.pressed {
            col = tint(col, t.colors.c(&t.colors.text), m.pressed_tint_alpha);
        } else if state.hovered {
            col = tint(col, t.colors.c(&t.colors.text), m.hover_tint_alpha);
        }
    }
    if state.disabled {
        col = col.with_alpha(m.disabled_alpha);
    }
    col
}

/// Paint a switch with top-left at (x, y); `frac` is
/// the on-ness (animate it, or pass 0.0/1.0).
pub fn draw_switch(ctx: &cairo::Context, x: f64, y: f64, frac: f64, state: ControlState, m: &Metrics, t: &Theme) {
    let f = frac.clamp(0.0, 1.0);
    markhor_render::fill_rounded(ctx, x, y, SWITCH_W as f64, SWITCH_H as f64,
        SWITCH_H as f64 / 2.0, switch_track_color(f, state, m, t));
    let knob_d = SWITCH_H as f64 - 4.0;
    let knob_x = x + 2.0 + (SWITCH_W as f64 - knob_d - 4.0) * f;
    let knob = if state.disabled {
        Rgba(1.0, 1.0, 1.0, m.disabled_alpha)
    } else {
        Rgba(1.0, 1.0, 1.0, 1.0)
    };
    markhor_render::fill_rounded(ctx, knob_x, y + 2.0, knob_d, knob_d,
        knob_d / 2.0, knob);
}

/// R212 global slider: one track + knob. Sliders had
/// drifted: volume track 6 border 0.5 with an accent
/// donut knob (r8 + surface centre); Settings track 6
/// border full, white knob r9 border stroke; Control/
/// panel track 6 ink 0.35, white knob r8; Photos track
/// button_height/6 border 0.6, surface knob with accent
/// stroke. One 6px track (radius 3), border track,
/// accent fill, white knob r9 with border stroke;
/// disabled dims by disabled_alpha and fill goes
/// secondary (Settings' honest disabled read).
pub const SLIDER_TRACK_H: f64 = 6.0;
pub const SLIDER_KNOB_R: f64 = 9.0;

/// Knob centre x for `frac` over a track at x..x+w,
/// contained so the knob never leaves the track.
pub fn slider_knob_cx(x: f64, w: f64, frac: f64) -> f64 {
    let r = SLIDER_KNOB_R;
    x + r + (w - 2.0 * r).max(0.0) * frac.clamp(0.0, 1.0)
}

pub fn draw_slider_knob(ctx: &cairo::Context, kx: f64, cy: f64, state: ControlState, m: &Metrics, t: &Theme) {
    let dim = if state.disabled { m.disabled_alpha } else { 1.0 };
    ctx.arc(kx, cy, SLIDER_KNOB_R, 0.0, std::f64::consts::TAU);
    markhor_render::set(ctx, Rgba(1.0, 1.0, 1.0, dim));
    let _ = ctx.fill();
    markhor_render::stroke_rounded(ctx, kx - SLIDER_KNOB_R, cy - SLIDER_KNOB_R,
        SLIDER_KNOB_R * 2.0, SLIDER_KNOB_R * 2.0, SLIDER_KNOB_R,
        t.colors.c(&t.colors.border).with_alpha(dim), 1.0);
}

/// Track + fill + knob for a 0..1 slider. Fill runs
/// from `fill_from` (0.0 normally, 0.5 for centred
/// sliders like Photos brightness) to `frac`.
pub fn draw_slider(ctx: &cairo::Context, x: f64, cy: f64, w: f64, frac: f64, fill_from: f64, state: ControlState, m: &Metrics, t: &Theme) {
    let dim = if state.disabled { m.disabled_alpha } else { 1.0 };
    let y = cy - SLIDER_TRACK_H / 2.0;
    markhor_render::fill_rounded(ctx, x, y, w.max(0.0), SLIDER_TRACK_H,
        SLIDER_TRACK_H / 2.0, t.colors.c(&t.colors.border).with_alpha(dim));
    let kx = slider_knob_cx(x, w, frac);
    let fx = slider_knob_cx(x, w, fill_from);
    let (fx, fw) = if kx >= fx { (fx, kx - fx) } else { (kx, fx - kx) };
    if fw > 0.0 {
        let fill = if state.disabled {
            t.colors.c(&t.colors.text_secondary).with_alpha(dim)
        } else {
            t.colors.c(&t.colors.accent)
        };
        markhor_render::fill_rounded(ctx, fx, y, fw, SLIDER_TRACK_H,
            SLIDER_TRACK_H / 2.0, fill);
    }
    draw_slider_knob(ctx, kx, cy, state, m, t);
}

/// R213 global segmented control: one joined track.
/// Segmented rows were separate buttons with drifting
/// gaps (Calendar spacing_xs, Clock 6, Settings
/// spacing_sm, Files toolbar gap at caption size/24px
/// height) — four loose pills instead of one control.
/// One track (surface + border, control_radius),
/// selected segment as an inset accent-pair pill,
/// hover wash on unselected, labels ellipsised in
/// segment. Widths are the caller's measured segment
/// widths; total adds the 2px track inset both sides.
pub const SEGMENTED_INSET: i32 = 2;

pub fn segmented_total(widths: &[i32]) -> i32 {
    widths.iter().map(|w| (*w).max(0)).sum::<i32>() + 2 * SEGMENTED_INSET
}

#[allow(clippy::too_many_arguments)]
/// Returns segment rects (x, y, w, h) for hit
/// registration (hosts have differing hit types).
pub fn draw_segmented(
    ctx: &cairo::Context,
    x: i32, y: i32, h: i32,
    widths: &[i32], labels: &[&str], selected: usize,
    font_size: f64, hovered: Option<usize>,
    m: &Metrics, t: &Theme,
) -> Vec<(i32, i32, i32, i32)> {
    let total = segmented_total(widths);
    markhor_render::fill_rounded(ctx, x as f64, y as f64, total as f64,
        h as f64, m.control_radius, t.colors.c(&t.colors.surface));
    markhor_render::stroke_rounded(ctx, x as f64 + 0.5, y as f64 + 0.5,
        (total as f64 - 1.0).max(0.0), (h as f64 - 1.0).max(0.0),
        m.control_radius, t.colors.c(&t.colors.border).with_alpha(0.55), 1.0);
    let (accent_fill, accent_ink) = t.colors.accent_pair();
    let mut rects = Vec::new();
    let mut sx = x + SEGMENTED_INSET;
    for (i, w) in widths.iter().enumerate() {
        let w = (*w).max(0);
        if i == selected {
            markhor_render::fill_rounded(ctx, sx as f64,
                (y + SEGMENTED_INSET) as f64, w as f64,
                (h - 2 * SEGMENTED_INSET).max(0) as f64,
                (m.control_radius - SEGMENTED_INSET as f64).max(0.0),
                accent_fill);
        } else if hovered == Some(i) {
            markhor_render::fill_rounded(ctx, sx as f64,
                (y + SEGMENTED_INSET) as f64, w as f64,
                (h - 2 * SEGMENTED_INSET).max(0) as f64,
                (m.control_radius - SEGMENTED_INSET as f64).max(0.0),
                t.colors.c(&t.colors.selection).with_alpha(HOVER_WASH_ALPHA));
        }
        let ink = if i == selected {
            accent_ink
        } else {
            t.colors.c(&t.colors.text)
        };
        if let Some(label) = labels.get(i) {
            markhor_render::draw_text_box_vcenter(ctx, sx as f64, y as f64,
                w as f64, h as f64, &m.font_family, font_size,
                if i == selected {
                    markhor_render::Weight::Semibold
                } else {
                    markhor_render::Weight::Normal
                },
                ink, label, true);
        }
        rects.push((sx, y, w, h));
        sx += w;
    }
    rects
}

pub fn volume_slider(ctx: &cairo::Context, hits: &mut Hits, x: i32, y: i32, volume: i32, m: &Metrics, t: &Theme) {
    volume_slider_w(ctx, hits, x, y, volume, m.volume_slider_width, m, t);
}

/// v0.0.195: volume_slider bounded to a caller width
/// (the Player volume row at narrow widths); the
/// token width stays the default everywhere else.
#[allow(clippy::too_many_arguments)]
pub fn volume_slider_w(ctx: &cairo::Context, hits: &mut Hits, x: i32, y: i32, volume: i32, width: i32, m: &Metrics, t: &Theme) {
    let w = width.max(0);
    let cy = y as f64 + m.button_height as f64 / 2.0;
    let frac = volume.clamp(0, 100) as f64 / 100.0;
    draw_slider(ctx, x as f64, cy, w as f64, frac, 0.0,
        ControlState::default(), m, t);
    hits.push_kind(x, y, w, m.button_height, "volume", HitKind::Slider);
}

/// R207 global tooltip: one geometry + card for every
/// hover/scrub label. Sites had drifted: Dock label
/// small+1pt, 12px pads, menu_background at popup alpha,
/// radius_sm, border 0.5; Photos toolbar small, 10px
/// pads, opaque surface, control_radius, border 0.9,
/// fixed 26px height; Player scrub fixed 64x26,
/// hard-coded near-black fill, radius 8, semibold.
/// One measured size (small font, spacing_md side pads,
/// height from the real line box + spacing_xs top/bottom,
/// 26px floor at default text) and one card paint;
/// draw_tooltip_on_dark is the same card inverted for
/// dark stages (Player), ink pair from theme tokens
/// instead of a hard-coded colour.
pub fn tooltip_geom(text_w: f64, m: &Metrics) -> (f64, f64) {
    let w = text_w.max(0.0) + 2.0 * m.spacing_md.max(0) as f64;
    let h = (text_line_px(m.small_font_size, m.line_height_factor)
        + 2 * m.spacing_xs.max(0)) as f64;
    (w, h.max(26.0))
}

pub fn tooltip_size(ctx: &cairo::Context, text: &str, m: &Metrics) -> (f64, f64) {
    let (tw, _) = markhor_render::text_size(ctx, &m.font_family,
        m.small_font_size, markhor_render::Weight::Normal, text);
    tooltip_geom(tw, m)
}

/// Paint a tooltip card with its top-left at (x, y),
/// sized by tooltip_size. Returns (w, h).
pub fn draw_tooltip(ctx: &cairo::Context, x: f64, y: f64, text: &str, m: &Metrics, t: &Theme) -> (f64, f64) {
    let (w, h) = tooltip_size(ctx, text, m);
    markhor_render::fill_rounded(ctx, x, y, w, h, m.radius_sm,
        t.colors.c(&t.colors.menu_background).with_alpha(m.popup_card_alpha(false)));
    markhor_render::stroke_rounded(ctx, x, y, w, h, m.radius_sm,
        t.colors.c(&t.colors.border).with_alpha(0.5), 1.0);
    markhor_render::draw_text_box_vcenter(ctx, x, y, w, h, &m.font_family,
        m.small_font_size, markhor_render::Weight::Normal,
        t.colors.c(&t.colors.text), text, true);
    (w, h)
}

/// Same tooltip, inverted pair for dark stages.
pub fn draw_tooltip_on_dark(ctx: &cairo::Context, x: f64, y: f64, text: &str, m: &Metrics, t: &Theme) -> (f64, f64) {
    let (w, h) = tooltip_size(ctx, text, m);
    markhor_render::fill_rounded(ctx, x, y, w, h, m.radius_sm,
        t.colors.c(&t.colors.text).with_alpha(0.94));
    markhor_render::draw_text_box_vcenter(ctx, x, y, w, h, &m.font_family,
        m.small_font_size, markhor_render::Weight::Semibold,
        t.colors.c(&t.colors.surface), text, true);
    (w, h)
}

/// R36: the one scrollbar-thumb alpha. Sites had drifted
/// to 0.45 (menus/panel), 0.5, 0.7 (most apps) and 0.75
/// (gutter family): text_secondary blended at 0.7 over the
/// light surface measures 2.77:1 and at 0.45 only 1.85:1,
/// under the 3:1 non-text UI floor; 0.8 measures 3.35:1
/// light / 4.05:1 dark (asserted in tests below). Paint
/// every thumb `text_secondary.with_alpha(this)`.
pub const SCROLLBAR_THUMB_ALPHA: f64 = 0.8;

/// R205: the one scrollbar-thumb width. Painted widths
/// had drifted: 6px most apps, 8px Files gutter / Photos
/// grid / Player columns, 5px Settings selection modal —
/// the same gesture wore three thicknesses. Hit/track
/// geometry stays wider where it already is (grab area);
/// only the painted thumb unifies, centred in its track
/// by the caller where the track is wider.
pub const SCROLLBAR_THUMB_W: f64 = 6.0;

/// Paint one scrollbar thumb: SCROLLBAR_THUMB_W wide,
/// pill radius (half the width), shared alpha. Height
/// <= 0 paints nothing (no overflow, no thumb).
pub fn draw_scrollbar_thumb(ctx: &cairo::Context, x: f64, y: f64, h: f64, t: &Theme) {
    if h <= 0.0 {
        return;
    }
    markhor_render::fill_rounded(ctx, x, y, SCROLLBAR_THUMB_W, h,
        SCROLLBAR_THUMB_W / 2.0,
        t.colors.c(&t.colors.text_secondary).with_alpha(SCROLLBAR_THUMB_ALPHA));
}

/// v0.0.65 scrollbar thumb geometry: (thumb_y, thumb_h) for a
/// track at `track_y`/`track_h`, a `view_h` viewport and
/// `max_scroll` of hidden content at offset `scroll`. The
/// thumb is the visible fraction of the track (28 px floor,
/// the long-standing Files/Photos value), positioned
/// proportionally; NO overflow means NO thumb (height
/// 0) — it used to return a full-track thumb, so any
/// caller that painted without its own overflow guard
/// (Files "always" visibility, owner QEMU test:
/// scrollbars where nothing scrolls) showed a solid bar
/// down an empty list. Height 0 paints and hits nothing,
/// which makes the shared helper safe by construction.
/// Pure; shared by Files (icon + list) and Photos so the
/// painted thumb and the drag hit-test can never disagree.
pub fn scrollbar_thumb(track_y: i32, track_h: i32, view_h: i32, max_scroll: i32, scroll: i32) -> (i32, i32) {
    if max_scroll <= 0 || track_h <= 0 {
        return (track_y, 0);
    }
    let content_h = (view_h.max(0) + max_scroll) as f64;
    let thumb_h = ((track_h as f64 * view_h.max(0) as f64 / content_h) as i32).clamp(28.min(track_h), track_h);
    let travel = (track_h - thumb_h).max(0) as f64;
    let frac = (scroll.clamp(0, max_scroll) as f64 / max_scroll as f64).clamp(0.0, 1.0);
    (track_y + (travel * frac) as i32, thumb_h)
}

/// v0.0.65 scrollbar thumb drag: the scroll offset for a
/// pointer at `pointer_y` that grabbed the thumb
/// `grab_offset` px below its top. The grab offset is
/// preserved (no jump on grab, a plain click on the thumb
/// changes nothing) and the thumb tracks the pointer 1:1
/// along its travel, clamped at both ends. Pure.
pub fn scrollbar_drag_scroll(pointer_y: i32, grab_offset: i32, track_y: i32, track_h: i32, thumb_h: i32, max_scroll: i32) -> i32 {
    if max_scroll <= 0 {
        return 0;
    }
    let travel = (track_h - thumb_h).max(1) as f64;
    let frac = ((pointer_y - grab_offset - track_y) as f64 / travel).clamp(0.0, 1.0);
    (frac * max_scroll as f64).round() as i32
}

/// v0.0.65 scrollbar track click (the scrollbar_click token):
/// "position" jumps proportionally to the click, "page"
/// pages `page` px towards it from `current`. Pure; this is
/// the exact behaviour Files has had since v0.0.8, now shared
/// with Photos.
pub fn scrollbar_click_scroll(y: i32, track_y: i32, track_h: i32, current: i32, max_scroll: i32, page: i32, position: bool) -> i32 {
    if max_scroll <= 0 {
        return 0;
    }
    let frac = (y - track_y) as f64 / track_h.max(1) as f64;
    if position {
        ((frac * max_scroll as f64) as i32).clamp(0, max_scroll)
    } else {
        let cur_frac = current as f64 / max_scroll as f64;
        if frac > cur_frac {
            (current + page).min(max_scroll)
        } else {
            (current - page).max(0)
        }
    }
}

/// v0.0.224: scrollbar_visibility token, one decision for
/// every thumb: "when-scrolling" shows only while dragging
/// or within 1.2 s of the last scroll; anything else
/// (automatic/always) always shows. Paint AND press must
/// both gate on this — a painted-but-dead thumb (Settings
/// content, modal, menus before v0.0.224) is the defect.
/// Pure.
pub fn scrollbar_shown(visibility: &str, dragging: bool, since_scroll_ms: u128) -> bool {
    match visibility {
        "when-scrolling" => dragging || since_scroll_ms < 1200,
        _ => true,
    }
}

/// Middle-ellipsise `text` to fit `max_w` under `measure`
/// (v0.0.58): head and tail both survive, joined by "…", the
/// macOS path-field truncation. Pure; unit-tested with a fake
/// measure. Returns the text unchanged when it already fits.
pub fn ellipsize_middle(text: &str, max_w: f64, measure: &dyn Fn(&str) -> f64) -> String {
    if measure(text) <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    // Longest head+tail (split evenly, tail favoured by one
    // char so a filename survives) whose measured width with
    // the ellipsis fits.
    let mut best: Option<String> = None;
    for keep in 0..=chars.len() {
        let tail = keep / 2 + keep % 2;
        let head = keep - tail;
        let cand: String = chars[..head]
            .iter()
            .chain(std::iter::once(&'…'))
            .chain(chars[chars.len() - tail..].iter())
            .collect();
        if measure(&cand) <= max_w {
            best = Some(cand);
        } else if best.is_some() {
            break;
        }
    }
    best.unwrap_or_else(|| "…".to_string())
}

/// A text field: rounded surface, the text (scrolled to the cursor),
/// and a caret when focused.
#[allow(clippy::too_many_arguments)]
pub fn text_field(
    ctx: &cairo::Context,
    hits: &mut Hits,
    x: i32,
    y: i32,
    w: i32,
    text: &str,
    cursor: usize,
    focused: bool,
    placeholder: &str,
    action: &str,
    m: &Metrics,
    t: &Theme,
) {
    text_field_state(ctx, hits, x, y, w, text, cursor, focused, placeholder, action, ControlState { focused, ..Default::default() }, m, t);
}

/// v0.0.19: text field with control states — hover tint,
/// disabled fade, focus ring, BLINKING caret (caret_blink_ms
/// token), and a TextField hit kind so HoverTracker shows the
/// I-beam cursor over it.
#[allow(clippy::too_many_arguments)]
pub fn text_field_state(
    ctx: &cairo::Context,
    hits: &mut Hits,
    x: i32,
    y: i32,
    w: i32,
    text: &str,
    cursor: usize,
    focused: bool,
    placeholder: &str,
    action: &str,
    state: ControlState,
    m: &Metrics,
    t: &Theme,
) {
    text_field_state_inset(ctx, hits, x, y, w, text, cursor, focused,
        placeholder, action, state, 0.0, m, t);
}

/// text_field_state with extra left inset (search icon).
#[allow(clippy::too_many_arguments)]
pub fn text_field_state_inset(
    ctx: &cairo::Context,
    hits: &mut Hits,
    x: i32,
    y: i32,
    w: i32,
    text: &str,
    cursor: usize,
    focused: bool,
    placeholder: &str,
    action: &str,
    state: ControlState,
    extra_left: f64,
    m: &Metrics,
    t: &Theme,
) {
    let h = m.field_height as f64;
    let mut bg = t.colors.c(&t.colors.surface);
    if state.hovered && !state.disabled && !focused {
        bg = tint(bg, t.colors.c(&t.colors.text), m.hover_tint_alpha);
    }
    if state.disabled {
        bg = bg.with_alpha(m.disabled_alpha);
    }
    markhor_render::fill_rounded(ctx, x as f64, y as f64, w as f64, h, m.control_radius, bg);
    if !focused && !state.focused {
        // Same borderless-field fix as buttons: an unfocused
        // field must still read as a field (round-2 audit:
        // Music playlist name / Weather city / Player path
        // were invisible until clicked).
        let ba = if state.disabled { m.disabled_alpha } else { 0.55 };
        markhor_render::stroke_rounded(ctx, x as f64 + 0.5, y as f64 + 0.5,
            (w as f64 - 1.0).max(0.0), (h - 1.0).max(0.0), m.control_radius,
            t.colors.c(&t.colors.border).with_alpha(ba), 1.0);
    }
    if focused || state.focused {
        // R202: editing focus and Tab focus are the same
        // ring (was a 1.5px rect stroke for one, the
        // offset ring for the other).
        let (rx, ry, rw, rh, rr) = focus_ring_geom(x as f64, y as f64, w as f64, h, m);
        stroke_focus_ring(ctx, rx, ry, rw, rh, rr, m, t);
    }
    let text_col = if state.disabled {
        t.colors.c(&t.colors.text).with_alpha(m.disabled_alpha)
    } else {
        t.colors.c(&t.colors.text)
    };
    // v0.0.31: text inset is the row_padding_x token (was a
    // literal 10), text at the base size, ink-centred.
    let pad = m.row_padding_x.max(0) as f64 + extra_left.max(0.0);
    if text.is_empty() {
        // v0.0.161: placeholder ellipsises inside the
        // field (was unbounded: "/path or album name"
        // at font_size 17 painted past the Photos
        // sidebar over the grid captions).
        // R210: placeholder fades with the field when
        // disabled (was full secondary ink, brighter
        // than disabled text, so a disabled empty field
        // read as enabled).
        let ph_col = if state.disabled {
            t.colors.c(&t.colors.text_secondary).with_alpha(m.disabled_alpha)
        } else {
            t.colors.c(&t.colors.text_secondary)
        };
        markhor_render::draw_text_box_vcenter(ctx, x as f64 + pad, y as f64, (w as f64 - 2.0 * pad).max(0.0), h, &m.font_family, m.font_size, markhor_render::Weight::Normal, ph_col, placeholder, false);
        if focused && caret_visible(m, monotonic_ms()) {
            let (_, _, _, _, _, ascent, descent) = markhor_render::text_ink(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, "Ag");
            let baseline = y as f64 + h / 2.0 + (ascent - descent) / 2.0;
            markhor_render::set(ctx, t.colors.c(&t.colors.accent));
            ctx.rectangle(x as f64 + pad + 1.0, baseline - ascent, 1.6, ascent + descent);
            let _ = ctx.fill();
        }
    } else {
        let mut cur = cursor.min(text.len());
        while cur > 0 && !text.is_char_boundary(cur) { cur -= 1; }
        // R29: bidi-aware caret (prefix width put the caret
        // at the wrong end of Urdu text).
        let bw = markhor_render::caret_x(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, text, cur);
        let avail = w as f64 - pad - m.row_padding_x.max(0) as f64 - 4.0;
        // v0.0.58: an UNFOCUSED field whose text overflows
        // middle-ellipsises (macOS path-field behaviour)
        // instead of scrolling to the caret and hard-clipping
        // the head — the Player path field shipped showing
        // "ome/hatch/…/fixture.mkv" with the leading "/" and
        // part of "home" silently cut (v0.0.57 shots, light
        // and dark). Focused editing keeps scroll-to-caret.
        let display: String = if focused {
            text.to_string()
        } else {
            ellipsize_middle(text, avail, &|s| {
                markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, s).0
            })
        };
        let scroll = if focused {
            (bw - avail).max(0.0)
        } else {
            0.0
        };
        ctx.save().unwrap();
        ctx.rectangle(x as f64, y as f64, w as f64, h);
        ctx.clip();
        let baseline = markhor_render::draw_text_vcenter(ctx, x as f64 + pad - scroll, y as f64, h, &m.font_family, m.font_size, markhor_render::Weight::Normal, text_col, &display);
        if focused && caret_visible(m, monotonic_ms()) {
            let (_, _, _, _, _, ascent, descent) = markhor_render::text_ink(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, text);
            markhor_render::set(ctx, t.colors.c(&t.colors.accent));
            ctx.rectangle(x as f64 + pad + 1.0 + bw - scroll, baseline - ascent, 1.6, ascent + descent);
            let _ = ctx.fill();
        }
        ctx.restore().unwrap();
    }
    if state.disabled {
        hits.push_kind(x, y, w, m.field_height, action, HitKind::TextField);
        if let Some(d) = hits.disabled.last_mut() {
            *d = true;
        }
    } else {
        hits.push_kind(x, y, w, m.field_height, action, HitKind::TextField);
    }
}

/// R214 global search field: magnifier + clear, one
/// geometry. Every search box was a plain text_field
/// with a "Search" placeholder — nothing said search
/// except the word, and clearing meant select-all +
/// delete (Store/Preview bolted on separate clear
/// buttons). One field: vector magnifier at the left
/// inset, text shifted past it, and when text is
/// present a clear disc at the right registering
/// `clear_action` (None = paint only, for hosts whose
/// hits are throwaway). Clear hit registers after the
/// field hit so it wins hit-testing.
pub const SEARCH_ICON_INSET: f64 = 24.0;

/// Plain magnifier for app search bars. The Spotlight/
/// Moonlight icon itself is panel-only (owner correction
/// of the batch3 overreach); app search fields wear this
/// plain vector glyph — lens ring + handle — via the shared
/// search_field and every hand-drawn search surface
/// (Minder toolbar, Markpad pill, Reminders sidebar,
/// open/save panel) so they cannot drift apart.
/// (cx, cy) is the lens centre, r the lens radius.
pub fn draw_search_magnifier(ctx: &cairo::Context, cx: f64, cy: f64, r: f64, ink: Rgba) {
    markhor_render::set(ctx, ink);
    ctx.set_line_width((r * 0.32).max(1.2));
    ctx.set_line_cap(cairo::LineCap::Round);
    // Batch A: new_path first — cairo's arc() joins to
    // the current point a previous painter left (the
    // placeholder text end), which drew the long stray
    // slash up-right that made this plain magnifier
    // look like the Spotlight icon.
    ctx.new_path();
    ctx.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
    let _ = ctx.stroke();
    let d = r * 0.7071;
    ctx.new_path();
    ctx.move_to(cx + d, cy + d);
    ctx.line_to(cx + d + r * 0.85, cy + d + r * 0.85);
    let _ = ctx.stroke();
    ctx.new_path();
}

#[allow(clippy::too_many_arguments)]
pub fn search_field(
    ctx: &cairo::Context,
    hits: &mut Hits,
    x: i32,
    y: i32,
    w: i32,
    text: &str,
    cursor: usize,
    focused: bool,
    placeholder: &str,
    action: &str,
    clear_action: Option<&str>,
    m: &Metrics,
    t: &Theme,
) {
    search_field_state(ctx, hits, x, y, w, text, cursor, focused,
        placeholder, action, clear_action,
        ControlState { focused, ..Default::default() }, m, t);
}

/// search_field with an explicit hover/focus ControlState
/// (Preview/Store field() wrappers).
#[allow(clippy::too_many_arguments)]
pub fn search_field_state(
    ctx: &cairo::Context,
    hits: &mut Hits,
    x: i32,
    y: i32,
    w: i32,
    text: &str,
    cursor: usize,
    focused: bool,
    placeholder: &str,
    action: &str,
    clear_action: Option<&str>,
    st: ControlState,
    m: &Metrics,
    t: &Theme,
) {
    text_field_state_inset(ctx, hits, x, y, w, text, cursor, focused,
        placeholder, action, st,
        SEARCH_ICON_INSET, m, t);
    let h = m.field_height as f64;
    let cy = y as f64 + h / 2.0;
    let ink = t.colors.c(&t.colors.text_secondary);
    // Magnifier: the plain app-search glyph.
    let cx = x as f64 + m.row_padding_x.max(0) as f64 + 6.0;
    draw_search_magnifier(ctx, cx, cy - 1.0, 5.0, ink);
    // r300fix batch3: no clear action => no clear disc
    // (a painted-but-dead button is a defect).
    if !text.is_empty() && clear_action.is_some() {
        let clear_cx = x as f64 + w as f64 - 14.0;
        ctx.new_path();
        ctx.arc(clear_cx, cy, 7.0, 0.0, std::f64::consts::TAU);
        markhor_render::set(ctx, ink.with_alpha(0.35));
        let _ = ctx.fill();
        markhor_render::draw_text_box_vcenter(ctx, clear_cx - 7.0, cy - 7.0,
            14.0, 14.0, &m.font_family, m.small_font_size,
            markhor_render::Weight::Bold,
            t.colors.c(&t.colors.surface), "\u{d7}", true);
        if let Some(clear) = clear_action {
            hits.push((clear_cx - 10.0) as i32, y, 20, m.field_height, clear);
        }
    }
}

/// R210 global text-field selection band geometry:
/// (band_x, band_y, band_w, band_h, scroll). The five
/// editor copies (Calendar/Contacts/Notes/Reminders/
/// Stickies common.rs) each hard-coded x+10 / y+4 /
/// 20px band / 28px clip / w-30 scroll room, so at a
/// larger field_height or row_padding_x the band sat
/// off the ink and scrolled differently from the field
/// text under it (text_field scrolls at w-2*pad-4).
/// One geometry from the same tokens text_field uses.
pub fn text_field_selection_band(
    x: i32, y: i32, w: i32,
    lo_w: f64, hi_w: f64, cursor_w: f64,
    m: &Metrics,
) -> (f64, f64, f64, f64, f64) {
    let pad = m.row_padding_x.max(0) as f64;
    let avail = w as f64 - 2.0 * pad - 4.0;
    let scroll = (cursor_w - avail).max(0.0);
    let inset_y = m.spacing_xs.max(0) as f64;
    (x as f64 + pad + lo_w - scroll,
     y as f64 + inset_y,
     (hi_w - lo_w).max(2.0),
     (m.field_height as f64 - 2.0 * inset_y).max(0.0),
     scroll)
}

/// Real pixel line height for a theme font size.
///
/// ROOT CAUSE of the tight-lines / card-bottom-padding
/// defect (owner Weather screenshot, 2026-12-17): theme
/// font sizes are POINTS. `markhor_render::make_layout`
/// passes them to Pango `set_size` (points, never
/// `set_absolute_size`), and pangocairo renders at its
/// 96 dpi default (nothing calls set_resolution), so
/// 11 pt is a 14.7 px em — measured Inter logical line
/// 19 px, ink 15-16 px; 10 pt logical 17, ink 14.
/// Geometry that used `font_size.ceil()` (11) or even
/// `size * line_height_factor` (14.85) as a PIXEL line
/// box therefore under-reserved every line by ~5 px:
/// the Weather stat card was "balanced" on paper
/// (spacing_sm 8 top/bottom) but measured 10 px ink
/// padding on top, 4 px under the value, 2 px between
/// the Humidity descender and the 64% ink.
/// This converts points to pixels first, then applies
/// the line-height factor: 11 pt -> 20, 10 pt -> 18,
/// 17 pt -> 31. Use for stacked-line advances and card
/// line boxes; ink-centred boxes (draw_text_box_vcenter)
/// do not need it.
pub fn text_line_px(size: f64, line_height_factor: f64) -> i32 {
    // 1e-9: 10 pt is exactly 18.0, not 19 by float dust.
    (size.max(0.0) * 96.0 / 72.0 * line_height_factor.max(1.0) - 1e-9).ceil() as i32
}

/// v0.0.211 (owner card-padding defect, all apps): shared
/// two-line label/value card geometry. Balanced token
/// padding (spacing_sm) top AND bottom, label/value line
/// boxes from the font sizes, height grows with text —
/// never the old 3px-top/3px-bottom Weather card where
/// the value ink sat on the card edge.
/// 2026-12-17: line boxes are real pixel lines
/// (text_line_px), not point sizes read as pixels, so
/// the balance holds for INK, not just on paper:
/// default card 41 -> 58 px (label at +8, value at +30).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TwoLineCard {
    pub pad_x: i32,
    pub pad_y: i32,
    pub label_off: i32,
    pub value_off: i32,
    pub label_h: i32,
    pub value_h: i32,
    pub height: i32,
}

/// Scalar form, for geometry fns that take tokens rather
/// than a whole Metrics (Weather's vertical chain) — one
/// formula, so a copy can never drift tight again.
#[allow(clippy::too_many_arguments)]
pub fn two_line_card_geom_for(font_size: f64, small_font_size: f64,
                              line_height_factor: f64, spacing_xs: i32,
                              spacing_sm: i32, pad_x: i32) -> TwoLineCard {
    let pad_y = spacing_sm.max(0);
    let label_h = text_line_px(small_font_size, line_height_factor);
    let value_h = text_line_px(font_size, line_height_factor);
    let gap = spacing_xs.max(0);
    TwoLineCard {
        pad_x: pad_x.max(0),
        pad_y,
        label_off: pad_y,
        value_off: pad_y + label_h + gap,
        label_h,
        value_h,
        height: pad_y + label_h + gap + value_h + pad_y,
    }
}

pub fn two_line_card_geom(m: &Metrics) -> TwoLineCard {
    two_line_card_geom_for(m.font_size, m.small_font_size,
        m.line_height_factor, m.spacing_xs, m.spacing_sm,
        m.row_padding_x)
}

/// Paint a two-line label/value card (Weather detail
/// cards and kin) with the shared geometry.
#[allow(clippy::too_many_arguments)]
pub fn two_line_card(ctx: &cairo::Context, x: i32, y: i32, w: i32,
                     label: &str, value: &str, m: &Metrics, t: &Theme) {
    let g = two_line_card_geom(m);
    markhor_render::fill_rounded(ctx, x as f64, y as f64, w as f64,
        g.height as f64, m.radius_md,
        t.colors.c(&t.colors.surface).with_alpha(0.7));
    let tw = (w - g.pad_x - m.spacing_sm).max(0) as f64;
    markhor_render::draw_text_box(ctx, (x + g.pad_x) as f64,
        (y + g.label_off) as f64, tw, &m.font_family,
        m.small_font_size, markhor_render::Weight::Semibold,
        t.colors.c(&t.colors.text_secondary), label, false);
    markhor_render::draw_text_box(ctx, (x + g.pad_x) as f64,
        (y + g.value_off) as f64, tw, &m.font_family,
        m.font_size, markhor_render::Weight::Semibold,
        t.colors.c(&t.colors.text), value, false);
}

/// Height of the empty-state block below its centre
/// `cy` (icon half + title + two hint lines), so a
/// caller placing a CTA under it — or centring the
/// block in the space above a bottom bar — derives
/// the offset from the live text size instead of a
/// fixed constant. Round-6 audit at font_size 20
/// (the Settings maximum): every fixed-offset CTA
/// (Music +132, Weather +94, Notes +52) painted over
/// the hint, because the hint's two lines grow with
/// the font while the offset did not.
pub fn empty_state_below(m: &Metrics, hint: bool) -> f64 {
    36.0 + m.spacing_md as f64
        + markhor_render::line_height(m, m.heading_font_size)
        + if hint {
            m.spacing_xs as f64
                + 2.0 * markhor_render::line_height(m, m.font_size)
        } else {
            0.0
        }
}

/// Designed empty state (broken-spaces rule): centred glyph,
/// title, and a hint line — never a blank region.
/// Returns the y just below the hint (for CTA placement).
pub fn empty_state(
    ctx: &cairo::Context,
    icons: &mut markhor_render::IconCache,
    icon: &str,
    title: &str,
    hint: &str,
    cx: f64,
    cy: f64,
    m: &Metrics,
    t: &Theme,
) -> f64 {
    empty_state_w(ctx, icons, icon, title, hint, cx, cy, 600.0, m, t)
}

/// v0.0.165: empty_state bounded to a caller width —
/// the fixed 600 px text box clipped its hint past
/// the window edge in a narrow Reminders pane. Title
/// ellipsises inside `width`, hint wraps to two
/// centred lines inside it.
#[allow(clippy::too_many_arguments)]
pub fn empty_state_w(
    ctx: &cairo::Context,
    icons: &mut markhor_render::IconCache,
    icon: &str,
    title: &str,
    hint: &str,
    cx: f64,
    cy: f64,
    width: f64,
    m: &Metrics,
    t: &Theme,
) -> f64 {
    let width = width.max(0.0);
    icons.draw_icon(ctx, icon, "", cx - 36.0, cy - 36.0, 72.0);
    // v0.0.31: stacked text advances by line_height + spacing
    // tokens, not guessed constants.
    let title_y = cy + 36.0 + m.spacing_md as f64;
    // R201 global empty-state hierarchy: the title is the
    // one thing to read first, so it takes primary ink;
    // only the hint stays secondary. Title+hint both
    // secondary flattened every empty state (and Maps'
    // bespoke card already used primary, so the desktop
    // disagreed with itself). Applies to every
    // empty_state_w/_fit caller (Calendar, Contacts,
    // Fonts, Music, Notes, Photos, Player, Podcasts,
    // Preview, Reminders, Store, VoiceMemos, Weather).
    markhor_render::draw_text_box(ctx, cx - width / 2.0, title_y, width, &m.font_family, m.heading_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), title, true);
    if !hint.is_empty() {
        // The hint wraps to two centred lines instead of being
        // ellipsised mid-word (the Voice Notes empty state
        // shipped "…to rec…" in the v0.0.10 capture).
        markhor_render::draw_text_multiline(ctx, cx - width / 2.0, title_y + markhor_render::line_height(m, m.heading_font_size) + m.spacing_xs as f64, width, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), hint, 2, true);
    }
    cy + empty_state_below(m, !hint.is_empty())
}

/// Empty-state block fitted into [top, bottom]: the
/// icon shrinks first (72 -> 32), then the hint drops
/// to one ellipsised line, so the title/hint never
/// paint under a bottom bar. Round-6: Player's stage
/// above its transport bar is ~111 px at font_size 20
/// on a 1024x600 screen while the full block needs
/// ~172 — "No Video Open" sat behind the bar. Pure
/// geometry half: (icon_d, hint_lines, total_h).
pub fn empty_state_fit_geom(
    m: &Metrics, avail: f64, hint: bool,
) -> (f64, usize, f64) {
    let title_h = markhor_render::line_height(m, m.heading_font_size);
    let hint_line = markhor_render::line_height(m, m.font_size);
    let text_h = |lines: usize| {
        m.spacing_md as f64 + title_h
            + if hint && lines > 0 {
                m.spacing_xs as f64 + lines as f64 * hint_line
            } else {
                0.0
            }
    };
    for lines in [2usize, 1, 0] {
        if !hint && lines > 0 {
            continue;
        }
        let icon = (avail - text_h(lines)).clamp(0.0, 72.0);
        if icon >= 32.0 || lines == 0 {
            let icon = icon.max(0.0);
            return (icon, lines, icon + text_h(lines));
        }
    }
    (0.0, 0, text_h(0))
}

/// Paint [`empty_state_fit_geom`]'s block centred in
/// [top, bottom]. Returns the block bottom.
#[allow(clippy::too_many_arguments)]
pub fn empty_state_fit(
    ctx: &cairo::Context,
    icons: &mut markhor_render::IconCache,
    icon: &str,
    title: &str,
    hint: &str,
    cx: f64,
    top: f64,
    bottom: f64,
    width: f64,
    m: &Metrics,
    t: &Theme,
) -> f64 {
    let width = width.max(0.0);
    let (icon_d, lines, total) =
        empty_state_fit_geom(m, (bottom - top).max(0.0), !hint.is_empty());
    let y = top + ((bottom - top - total) / 2.0).max(0.0);
    if icon_d > 0.0 {
        icons.draw_icon(ctx, icon, "", cx - icon_d / 2.0, y, icon_d);
    }
    let title_y = y + icon_d + m.spacing_md as f64;
    // R201: primary-ink title, as empty_state_w.
    markhor_render::draw_text_box(ctx, cx - width / 2.0, title_y, width, &m.font_family, m.heading_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), title, true);
    if lines > 0 && !hint.is_empty() {
        markhor_render::draw_text_multiline(ctx, cx - width / 2.0, title_y + markhor_render::line_height(m, m.heading_font_size) + m.spacing_xs as f64, width, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), hint, lines as i32, true);
    }
    y + total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_delta_honours_scroll_direction() {
        // Natural (factor -1): wheel down (5) moves up-list.
        assert_eq!(wheel_delta(5, 3.0, -1.0), -3);
        assert_eq!(wheel_delta(4, 3.0, -1.0), 3);
        // Traditional (+1) keeps the raw sign.
        assert_eq!(wheel_delta(5, 3.0, 1.0), 3);
        assert_eq!(wheel_delta(4, 3.0, 1.0), -3);
        // Speed scales; slow speed never dead-zones.
        assert_eq!(wheel_delta(5, 3.0, 2.0), 6);
        assert_eq!(wheel_delta(5, 1.0, -0.25), -1);
        assert_eq!(wheel_delta(1, 3.0, 1.0), 0);
        assert_eq!(wheel_delta(5, 3.0, 0.0), 0);
    }

    #[test]
    fn empty_state_fit_shrinks_into_bounds() {
        // Round-6: Player stage above its bar ~111px at
        // font_size 20; full block needs ~172.
        let mut m = Metrics::default();
        m.font_size = 20.0;
        m.heading_font_size = 22.0;
        let (icon, lines, total) = empty_state_fit_geom(&m, 111.0, true);
        assert!(total <= 111.0, "total {total}");
        assert!(icon >= 0.0 && lines <= 2);
        // Roomy bounds keep the full 72px icon, 2 lines.
        let (icon, lines, total) = empty_state_fit_geom(&m, 400.0, true);
        assert_eq!((icon, lines), (72.0, 2));
        assert!((total - (36.0 + empty_state_below(&m, true))).abs() < 0.01);
        // Below grows with text size (fixed CTA offsets
        // were the defect).
        let d = Metrics::default();
        assert!(empty_state_below(&m, true) > empty_state_below(&d, true) + 30.0);
    }

    #[test]
    fn normalize_shortcut_label_one_spelling() {
        assert_eq!(normalize_shortcut_label("New Tab  Cmd+T"), "New Tab  Ctrl+T");
        assert_eq!(normalize_shortcut_label("Save  Cmd+Shift+S"), "Save  Ctrl+Shift+S");
        assert_eq!(normalize_shortcut_label("Shift+Ctrl+Delete"), "Ctrl+Shift+Delete");
        assert_eq!(normalize_shortcut_label("Open"), "Open");
    }

    #[test]
    fn button_label_style_glyph_vs_text() {
        let m = Metrics::default();
        for g in ["‹", "›", "+", "−", "×", "⟲"] {
            assert_eq!(button_label_style(g, &m).0, m.heading_font_size, "{g}");
        }
        assert_eq!(button_label_style("Open", &m).0, m.font_size);
        assert_eq!(button_label_style("1", &m).0, m.font_size);
        assert_eq!(button_label_style("", &m).0, m.font_size);
    }

            #[test]
    fn r292_popup_alpha_pair() {
        assert_eq!(popup_surface_alpha(true), 0.94);
        assert_eq!(popup_surface_alpha(false), 1.0);
        assert!(POPUP_BORDER_ALPHA > 0.5 && POPUP_BORDER_ALPHA < 0.8);
    }

    #[test]
    fn r291_card_radius_token() {
        let m = Metrics::default();
        assert_eq!(card_radius(&m), m.window_radius + 6.0);
    }

    #[test]
    fn r290_icon_label_gap_one_token() {
        let m = Metrics::default();
        assert_eq!(icon_label_x(8.0, 16.0, &m), 8.0 + 16.0 + m.spacing_sm as f64);
        assert_eq!(sidebar_label_x(8.0, 16.0, &m), icon_label_x(8.0, 16.0, &m));
    }

    #[test]
    fn r289_separator_geom_clamped() {
        assert_eq!(separator_geom(0.0, 200.0, 14.0), (14.0, 172.0));
        assert_eq!(separator_geom(10.0, 20.0, 14.0), (20.0, 0.0));
        assert_eq!(separator_geom(0.0, 100.0, -5.0), (0.0, 100.0));
    }

    #[test]
    fn r288_table_row_fill_pair() {
        let t = Theme::builtin("light");
        assert!(table_row_fill(true, true, &t).is_some());
        assert!(table_row_fill(false, true, &t).is_some());
        assert!(table_row_fill(false, false, &t).is_none());
        assert!(TABLE_HEADER_ALPHA < TABLE_ZEBRA_ALPHA);
    }

    #[test]
    fn r298_fraction_count_labels() {
        assert_eq!(fmt_selected(3, 1234), "3 of 1,234 selected");
        assert_eq!(fmt_selected(9, 4), "9 of 9 selected");
        assert_eq!(fmt_done_of(2, 5, "subtasks"), "2/5 subtasks");
    }

    #[test]
    fn r297_untitled_label_fallback() {
        assert_eq!(untitled_label("", ""), "Untitled");
        assert_eq!(untitled_label("feed", "  "), "Untitled feed");
        assert_eq!(untitled_label("event", " Lunch "), "Lunch");
    }

    #[test]
    fn r287_priority_marks_clamped() {
        assert_eq!(priority_marks(3), "!!! ");
        assert_eq!(priority_marks(9), "!!! ");
        assert_eq!(priority_label(0), "Priority: None");
        assert_eq!(priority_label(-2), "Priority: None");
    }

    #[test]
    fn r286_fmt_repeat_label() {
        assert_eq!(fmt_repeat("daily", 1), "Every day");
        assert_eq!(fmt_repeat("week", 3), "Every 3 weeks");
        assert_eq!(fmt_repeat("", 1), "Never");
    }

    #[test]
    fn r285_fmt_coord_hemispheres() {
        assert_eq!(fmt_coord(31.5204, 74.3587), "31.5204\u{b0} N, 74.3587\u{b0} E");
        assert_eq!(fmt_coord(-33.86, -151.21), "33.8600\u{b0} S, 151.2100\u{b0} W");
        assert_eq!(fmt_coord(f64::NAN, 999.0), "0.0000\u{b0} N, 180.0000\u{b0} E");
    }

    #[test]
    fn r284_fmt_temp_spelling() {
        assert_eq!(fmt_temp_c(21.4, false), "21\u{b0}C");
        assert_eq!(fmt_temp_c(-0.4, false), "0\u{b0}C");
        assert_eq!(fmt_temp_c(0.0, true), "32\u{b0}F");
    }

    #[test]
    fn r282_fmt_zoom_spelling() {
        assert_eq!(fmt_zoom(1.0), "100%");
        assert_eq!(fmt_zoom(0.004), "0.4%");
        assert_eq!(fmt_zoom(f64::NAN), "0%");
    }

    #[test]
    fn r281_fmt_index_of_clamped_grouped() {
        assert_eq!(fmt_index_of("Page", 2, 12), "Page 3 of 12");
        assert_eq!(fmt_index_of("", 0, 1234), "1 of 1,234");
        assert_eq!(fmt_index_of("Image", 99, 12), "Image 12 of 12");
    }

    #[test]
    fn r280_fmt_percent_clamped() {
        assert_eq!(fmt_percent(42), "42%");
        assert_eq!(fmt_percent(101), "100%");
        assert_eq!(fmt_percent(-1), "0%");
    }

    #[test]
    fn r279_password_mask_capped() {
        assert_eq!(password_mask("abc").chars().count(), 3);
        assert_eq!(password_mask(&"x".repeat(80)).chars().count(), 32);
        assert_eq!(password_mask(""), "");
    }

    #[test]
    fn r277_fmt_date_long_one_spelling() {
        let d = Date { y: 2027, m: 1, d: 1 };
        assert_eq!(fmt_date_long(&d), "Friday 1 January 2027");
        assert_eq!(fmt_date_long_short(&d), "Friday 1 January");
        assert_eq!(fmt_month_year(2027, 1), "January 2027");
        assert_eq!(fmt_month_year(2027, 13), "December 2027");
    }

    #[test]
    fn r254_fmt_duration_one_spelling() {
        assert_eq!(fmt_duration(0.0), "0:00");
        assert_eq!(fmt_duration(65.4), "1:05");
        assert_eq!(fmt_duration(65.6), "1:06");
        assert_eq!(fmt_duration(4500.0), "1:15:00");
        assert_eq!(fmt_duration(f64::NAN), "0:00");
        assert_eq!(fmt_duration(-30.0), "0:00");
    }

    #[test]
    fn r253_relative_day_and_age_group() {
        let today = Date { y: 2027, m: 1, d: 2 }; // Saturday
        let d = |day| Date { y: 2027, m: 1, d: day };
        assert_eq!(relative_day_label(&d(2), &today), "Today");
        assert_eq!(relative_day_label(&d(1), &today), "Yesterday");
        assert_eq!(relative_day_label(&d(3), &today), "Tomorrow");
        assert_eq!(relative_day_label(&d(4), &today), "Monday");
        assert_eq!(relative_day_label(&d(20), &today), "2027-01-20");
        assert_eq!(relative_age_group(-3600), "Today");
        assert_eq!(relative_age_group(90_000), "Yesterday");
        assert_eq!(relative_age_group(300_000), "Previous 7 Days");
        assert_eq!(relative_age_group(9_999_999), "Earlier");
    }

                                        #[test]
    fn r272_page_range() {
        assert!(valid_page_range(""));
        assert!(valid_page_range("All"));
        assert!(valid_page_range("1-3,5"));
        assert!(valid_page_range("2"));
        assert!(!valid_page_range("0"));
        assert!(!valid_page_range("3-1"));
        assert!(!valid_page_range("a-b"));
        assert!(!valid_page_range("1,,2"));
        assert!(!valid_page_range("-3"));
    }

    #[test]
    fn r271_capture_label_y() {
        assert_eq!(capture_label_y(100, 200, 800, 20), 74);
        assert_eq!(capture_label_y(0, 200, 800, 20), 206);
        assert_eq!(capture_label_y(0, 790, 800, 20), 780);
    }

    #[test]
    fn r269_transport_labels() {
        assert_eq!(play_pause_label(true, false), "Pause");
        assert_eq!(play_pause_label(true, true), "Resume");
        assert_eq!(play_pause_label(false, false), "Play");
        assert_eq!(play_pause_glyph(true), "\u{275a}\u{275a}");
        assert_eq!(play_pause_glyph(false), "\u{25b6}");
    }

    #[test]
    fn r268_weekend_cols() {
        assert!(!is_weekend_col(0) && !is_weekend_col(4));
        assert!(is_weekend_col(5) && is_weekend_col(6));
        assert!(!is_weekend_col(7));
    }

    #[test]
    fn r267_list_jump_clamps() {
        assert_eq!(list_jump(0, 40, 8), 8);
        assert_eq!(list_jump(35, 40, 8), 39);
        assert_eq!(list_jump(3, 40, i32::MIN), 0);
        assert_eq!(list_jump(3, 40, i32::MAX), 39);
        assert_eq!(list_jump(0, 0, 8), 0);
    }

    #[test]
    fn r263_drag_ghost_geom_and_badge() {
        let m = Metrics::default();
        let (w1, h, off) = drag_ghost_geom(60, 1, &m);
        let (w2, _, _) = drag_ghost_geom(60, 5, &m);
        assert!(w2 > w1 && h > 0 && off > 0);
        assert_eq!(drag_badge_label(5), "5");
        assert_eq!(drag_badge_label(1000), "99+");
    }

    #[test]
    fn r262_focus_order_reading_order() {
        let mut h = Hits::default();
        // Painted content-first, toolbar last, dialog
        // buttons right-first: Tab must still read
        // toolbar, field, Cancel, OK.
        h.push_kind(20, 100, 200, 24, "field", HitKind::TextField);
        h.push_kind(300, 300, 80, 24, "ok", HitKind::Button);
        h.push_kind(200, 302, 80, 24, "cancel", HitKind::Button);
        h.push_kind(20, 10, 60, 24, "toolbar", HitKind::Button);
        assert_eq!(h.focus_order(), vec!["toolbar", "field", "cancel", "ok"]);
    }

    #[test]
    fn r261_tooltip_due_delay() {
        let m = Metrics::default();
        assert!(!tooltip_due(0, &m));
        assert!(tooltip_due(m.tooltip_delay_ms, &m));
        assert_eq!(m.tooltip_delay_ms, m.dock_label_delay_ms);
    }

    #[test]
    fn r258_stepper_width_one() {
        let m = Metrics::default();
        assert_eq!(stepper_button_width(&m), 30);
    }

    #[test]
    fn pill_radius_is_half_height() {
        assert_eq!(pill_radius(6.0), 3.0);
        assert_eq!(pill_radius(5.0), 2.5);
        assert_eq!(pill_radius(0.0), 0.0);
    }

    #[test]
    fn sidebar_label_follows_icon_size() {
        let m = Theme::builtin("light").metrics();
        assert_eq!(sidebar_label_x(16.0, 24.0, &m),
            16.0 + 24.0 + m.spacing_sm.max(0) as f64);
        assert!(sidebar_label_x(16.0, 28.0, &m) > sidebar_label_x(16.0, 20.0, &m));
    }

    #[test]
    fn divider_grab_zone_edges() {
        let m = Theme::builtin("light").metrics();
        assert!(divider_grab(200, 200, &m));
        assert!(divider_grab(200 + m.divider_grab_half_width, 200, &m));
        assert!(!divider_grab(201 + m.divider_grab_half_width, 200, &m));
        assert_eq!(divider_grab_start(200, &m), 200 - m.divider_grab_half_width);
    }

    #[test]
    fn check_glyph_scales_with_disc() {
        assert!((check_glyph_size(15.0) - 9.3).abs() < 0.01);
        assert!((check_glyph_size(20.0) - 12.4).abs() < 0.01);
    }

    #[test]
    fn banner_layout_text_fits() {
        let l = banner_layout(360.0);
        assert_eq!(l.text_x + l.text_w, 346.0);
        assert_eq!(banner_layout(50.0).text_w, 0.0);
    }

    #[test]
    fn scaled_window_min_endpoints() {
        assert_eq!(scaled_window_min(11.0, (680, 1120), (520, 650)), (680, 520));
        assert_eq!(scaled_window_min(20.0, (680, 1120), (520, 650)), (1120, 650));
        assert_eq!(scaled_window_min(9.0, (680, 1120), (520, 650)), (680, 520));
        assert_eq!(scaled_window_min(30.0, (680, 1120), (520, 650)), (1120, 650));
    }

    #[test]
    fn sort_arrow_spelling() {
        assert_eq!(sort_arrow(Some(true)), " \u{2191}");
        assert_eq!(sort_arrow(Some(false)), " \u{2193}");
        assert_eq!(sort_arrow(None), "");
    }

    #[test]
    fn modal_geom_centres_and_clamps() {
        let g = modal_geom(900, 600, 360, 240, 176);
        assert_eq!((g.cx, g.cy, g.cw), (270, 212, 360));
        assert_eq!(g.footer_y, g.cy + 176 - 52);
        // Narrow window: card never wider than window.
        assert!(modal_geom(300, 400, 460, 280, 176).cw <= 300);
    }

    #[test]
    fn count_badge_width_floor_and_growth() {
        assert_eq!(count_badge_w(4.0), 22.0);
        assert_eq!(count_badge_w(20.0), 34.0);
    }

    #[test]
    fn avatar_initials_font_scales_with_disc() {
        assert_eq!(avatar_initials_font(40.0, "A"), 16.0);
        assert!((avatar_initials_font(48.0, "AH") - 16.32).abs() < 0.01);
        assert_eq!(avatar_initials_font(0.0, "AH"), 0.0);
        // Two initials never larger than one at same disc.
        assert!(avatar_initials_font(56.0, "AH") < avatar_initials_font(56.0, "A"));
    }

    #[test]
    fn error_ink_reads_on_light_and_dark() {
        let mut t = Theme::builtin("light");
        t.colors.surface = "#fcfcfd".into();
        assert_eq!(error_ink(&t), Rgba::rgb("#d70015"));
        assert!(markhor_theme::contrast_ratio("#d70015", "#fcfcfd") >= 4.5);
        t.colors.surface = "#2c2c2e".into();
        assert_eq!(error_ink(&t), Rgba::rgb("#ff6961"));
        assert!(markhor_theme::contrast_ratio("#ff6961", "#2c2c2e") >= 4.5);
    }

    #[test]
    fn hairline_alpha_between_row_and_bar_drift() {
        // Stronger than the faintest grouped-row line,
        // weaker than a full border stroke.
        assert!(HAIRLINE_ALPHA > 0.45 && HAIRLINE_ALPHA < 1.0);
    }

    #[test]
    fn progress_fill_clamped_and_honest_at_zero() {
        assert_eq!(progress_fill_w(200.0, 0.0), 0.0);
        assert_eq!(progress_fill_w(200.0, 0.5), 100.0);
        assert_eq!(progress_fill_w(200.0, 1.7), 200.0);
        assert_eq!(progress_fill_w(200.0, -0.2), 0.0);
        assert_eq!(progress_fill_w(200.0, f64::NAN), 0.0);
        // Started work shows at least a pill dot, never
        // wider than a narrow track.
        assert_eq!(progress_fill_w(200.0, 0.001), PROGRESS_BAR_H);
        assert_eq!(progress_fill_w(4.0, 0.5), 4.0);
    }

    #[test]
    fn toolbar_row_one_gap_top_and_total() {
        let m = Metrics::default();
        assert_eq!(toolbar_gap(&m), 12);
        assert_eq!(toolbar_top(&m), m.spacing_md);
        assert_eq!(toolbar_row_total(&[104, 104], &m), 220);
        assert_eq!(toolbar_row_xs(&[104, 104], 500, &m), vec![280, 396]);
        assert_eq!(toolbar_row_total(&[], &m), 0);
    }

    #[test]
    fn sidebar_row_geom_one_inset_and_label() {
        let m = Metrics::default();
        let g = sidebar_row_geom(220, 44, m.sidebar_row_height, &m);
        assert_eq!(g.bubble_x, m.spacing_sm as f64);
        assert_eq!(g.bubble_w, 220.0 - 2.0 * m.spacing_sm as f64);
        assert_eq!(g.bubble_h, m.sidebar_row_height as f64);
        // Label aligns with section headings (x=16 default).
        assert_eq!(g.label_x, 16.0);
        // Narrow sidebar never paints negative width.
        assert_eq!(sidebar_row_geom(10, 0, 32, &m).bubble_w, 0.0);
    }

    #[test]
    fn segmented_total_adds_track_insets() {
        assert_eq!(segmented_total(&[58, 58, 58, 58]), 236);
        assert_eq!(segmented_total(&[]), 2 * SEGMENTED_INSET);
        assert_eq!(segmented_total(&[-5, 40]), 44);
    }

    #[test]
    fn slider_knob_contained_in_track() {
        assert_eq!(slider_knob_cx(100.0, 200.0, 0.0), 100.0 + SLIDER_KNOB_R);
        assert_eq!(slider_knob_cx(100.0, 200.0, 1.0), 300.0 - SLIDER_KNOB_R);
        assert_eq!(slider_knob_cx(100.0, 200.0, 0.5), 200.0);
        assert_eq!(slider_knob_cx(100.0, 200.0, 2.0), 300.0 - SLIDER_KNOB_R);
        // Narrow track: knob centred, never negative travel.
        assert_eq!(slider_knob_cx(0.0, 10.0, 1.0), SLIDER_KNOB_R);
    }

    #[test]
    fn switch_track_color_endpoints_and_disabled() {
        let m = Metrics::default();
        let t = Theme::builtin("light");
        let off = switch_track_color(0.0, ControlState::default(), &m, &t);
        let on = switch_track_color(1.0, ControlState::default(), &m, &t);
        assert_eq!(off, t.colors.c(&t.colors.border));
        assert_eq!(on, t.colors.c(&t.colors.accent));
        assert_ne!(off, on);
        let dis = switch_track_color(1.0,
            ControlState { disabled: true, ..Default::default() }, &m, &t);
        assert_eq!(dis.3, m.disabled_alpha);
        // Out-of-range frac clamps, never overshoots.
        assert_eq!(switch_track_color(2.0, ControlState::default(), &m, &t), on);
    }

    #[test]
    fn text_field_selection_band_follows_tokens() {
        let m = Metrics::default();
        let (bx, by, bw, bh, scroll) =
            text_field_selection_band(100, 50, 300, 20.0, 80.0, 40.0, &m);
        assert_eq!(bx, 100.0 + m.row_padding_x as f64 + 20.0);
        assert_eq!(by, 50.0 + m.spacing_xs as f64);
        assert_eq!(bw, 60.0);
        assert_eq!(bh, m.field_height as f64 - 2.0 * m.spacing_xs as f64);
        assert_eq!(scroll, 0.0);
        // Long text scrolls exactly like text_field.
        let avail = 300.0 - 2.0 * m.row_padding_x as f64 - 4.0;
        let (_, _, _, _, scroll) =
            text_field_selection_band(100, 50, 300, 0.0, 10.0, avail + 30.0, &m);
        assert_eq!(scroll, 30.0);
        // Taller field, taller band.
        let mut big = Metrics::default();
        big.field_height = 40;
        assert_eq!(text_field_selection_band(0, 0, 300, 0.0, 10.0, 0.0, &big).3,
            40.0 - 2.0 * m.spacing_xs as f64);
    }

    #[test]
    fn dialog_button_widths_equal_with_floor() {
        let m = Metrics::default();
        let surf = markhor_render::new_surface(4, 4);
        let ctx = cairo::Context::new(&surf).unwrap();
        let w = dialog_button_widths(&ctx, &["Cancel", "OK"], &m);
        assert_eq!(w[0], w[1]);
        assert!(w[0] >= DIALOG_BUTTON_MIN_W);
        let long = dialog_button_widths(&ctx,
            &["Cancel", "Replace Everything"], &m);
        assert_eq!(long[0], long[1]);
        assert!(long[0] > w[0]);
        assert!(dialog_button_widths(&ctx, &[], &m).is_empty());
    }

    #[test]
    fn menu_row_layout_shared_family_geometry() {
        let m = Metrics::default();
        let plain = menu_row_layout(&m, 240.0, 5.0, m.menu_item_height as f64, false);
        let check = menu_row_layout(&m, 240.0, 5.0, m.menu_item_height as f64, true);
        // Same bubble family; check column only moves text.
        assert_eq!(plain.bubble_x, check.bubble_x);
        assert_eq!(plain.bubble_h, check.bubble_h);
        assert!(check.text_x > plain.text_x);
        // Label box never reaches the bubble's right inset.
        assert!(plain.text_x + plain.text_max_w
            <= plain.bubble_x + plain.bubble_w - markhor_render::text_inset_x(&m) + 0.01);
        assert!(menu_label_extra_w(&m, true) > menu_label_extra_w(&m, false));
    }

    #[test]
    fn tooltip_geom_measured_pads_and_floor() {
        let m = Metrics::default();
        let (w, h) = tooltip_geom(40.0, &m);
        assert_eq!(w, 40.0 + 2.0 * m.spacing_md as f64);
        assert_eq!(h, 26.0);
        // Large text grows the card, never clips.
        let mut big = Metrics::default();
        big.small_font_size = 18.0;
        assert!(tooltip_geom(40.0, &big).1 > 26.0);
        assert_eq!(tooltip_geom(-5.0, &m).0, 2.0 * m.spacing_md as f64);
    }

    #[test]
    fn hover_wash_below_selection_pressed_between() {
        let sel = SELECTED_WASH_ALPHA;
        assert!(HOVER_WASH_ALPHA < PRESSED_WASH_ALPHA);
        assert!(PRESSED_WASH_ALPHA < sel);
        let st = |h, p, d| ControlState { hovered: h, pressed: p, disabled: d, focused: false };
        assert_eq!(hover_wash_alpha(st(false, false, false)), None);
        assert_eq!(hover_wash_alpha(st(true, false, false)), Some(HOVER_WASH_ALPHA));
        assert_eq!(hover_wash_alpha(st(true, true, false)), Some(PRESSED_WASH_ALPHA));
        assert_eq!(hover_wash_alpha(st(true, true, true)), None);
    }

    #[test]
    fn focus_ring_geom_one_rect_everywhere() {
        let m = Metrics::default();
        let (x, y, w, h, r) = focus_ring_geom(10.0, 20.0, 80.0, 24.0, &m);
        let i = m.focus_ring_inset as f64;
        assert_eq!((x, y, w, h), (10.0 - i, 20.0 - i, 80.0 + 2.0 * i, 24.0 + 2.0 * i));
        assert_eq!(r, m.control_radius + i);
        // Negative hand-edited inset never shrinks inside
        // the control border.
        let mut m2 = Metrics::default();
        m2.focus_ring_inset = -5;
        assert_eq!(focus_ring_geom(0.0, 0.0, 10.0, 10.0, &m2).2, 10.0);
    }

    #[test]
    fn empty_state_title_ink_outranks_hint() {
        // R201: title primary, hint secondary — the
        // measured gap must stay a real hierarchy in
        // both themes (light 16.4 vs 5.0, dark 12.8
        // vs 5.4 against surface at time of writing).
        for mode in ["light", "dark"] {
            let t = Theme::builtin(mode);
            let title = markhor_theme::contrast_ratio(
                &t.colors.text, &t.colors.surface);
            let hint = markhor_theme::contrast_ratio(
                &t.colors.text_secondary, &t.colors.surface);
            assert!(title > hint * 2.0, "{mode} {title} {hint}");
            assert!(hint >= 4.5, "{mode} hint {hint}");
        }
    }

    #[test]
    fn two_line_card_padding_balanced() {
        let mut m = Metrics::default();
        let g = two_line_card_geom(&m);
        assert_eq!(g.pad_y, m.spacing_sm);
        assert_eq!(g.label_off, g.pad_y);
        // bottom padding equals top padding exactly
        assert_eq!(g.height - (g.value_off + g.value_h), g.pad_y);
        // 2026-12-17: line boxes are PIXELS, not points.
        // Inter measured logical lines 17 (10 pt) / 19
        // (11 pt); the boxes must cover them, where the
        // old 10/11 boxes left 4 px under the value ink.
        assert_eq!((g.label_h, g.value_h), (18, 20));
        assert!(g.label_h >= 17 && g.value_h >= 19);
        assert_eq!((g.value_off, g.height), (30, 58));
        assert_eq!(text_line_px(11.0, 1.35), 20);
        assert_eq!(text_line_px(10.0, 1.35), 18);
        m.font_size = 17.0; m.small_font_size = 15.0;
        let g = two_line_card_geom(&m);
        assert_eq!((g.label_h, g.value_h), (27, 31));
        assert_eq!(g.height - (g.value_off + g.value_h), g.pad_y);
        assert!(g.height > 40);
    }

    #[test]
    fn volume_slider_math() {
        assert_eq!(volume_at_x(100, 100, 120), 0);
        assert_eq!(volume_at_x(220, 100, 120), 100);
        assert_eq!(volume_at_x(160, 100, 120), 50);
        assert_eq!(volume_at_x(130, 100, 120), 25);
        assert_eq!(volume_at_x(0, 100, 120), 0);
        assert_eq!(volume_at_x(9999, 100, 120), 100);
        assert_eq!(volume_at_x(100, 100, 0), 0);
    }

        #[test]
    fn button_label_pad_yields_to_measured_label() {
        assert_eq!(button_label_pad(122, 80.0, 10), 10.0);
        assert_eq!(button_label_pad(64, 45.0, 10), 9.0);
        assert_eq!(button_label_pad(30, 14.0, 10), 8.0);
        assert_eq!(button_label_pad(70, 85.0, 10), 0.0);
        assert_eq!(button_label_pad(0, 10.0, 10), 0.0);
    }

    #[test]
    fn default_geometry_fits_the_usable_screen() {
        // Panel 28 + titlebar 28, Dock reserve 92, margin 12
        // (the default tokens). Roomy screen: the preferred
        // default is untouched.
        assert_eq!(fit_default_geometry((1920, 1080), (110, 70, 940, 620), 56, 92, 12),
                   (110, 70, 940, 620));
        // Owner-class QEMU 1024x768: Calendar's old
        // 1120x660 at (90,60) is capped inside the margins,
        // below the panel and above the Dock band.
        // R5 edges: panel left (44) + dock left (92) at
        // 1024x600: window starts right of both, full height
        // band usable; panel bottom + dock right likewise.
        let g = fit_in_workarea((1024, 600), (120, 80, 920, 640), (136, 0, 28, 0), 12);
        assert_eq!(g, (148, 40, 864, 560));
        let g = fit_in_workarea((1024, 600), (120, 80, 920, 640), (0, 92, 28, 28), 12);
        assert_eq!(g.0 + g.2, 1024 - 92 - 12);
        assert!(g.1 + g.3 <= 600 - 28);
        let (x, y, w, h) = fit_default_geometry((1024, 768), (90, 60, 1120, 660), 56, 92, 12);
        assert_eq!((w, h), (1000, 620));
        assert!(x >= 12 && x + w <= 1024 - 12, "{x}+{w}");
        assert!(y >= 56 && y + h <= 768 - 92, "{y}+{h}");
        // 1280x720: a 620-tall list app at y=90 shrinks to
        // clear the Dock instead of sliding under it.
        let (_, y, _, h) = fit_default_geometry((1280, 720), (110, 90, 940, 620), 56, 92, 12);
        assert_eq!(h, 572);
        assert!(y + h <= 720 - 92);
        // Autohide Dock (reserve 0) keeps the height.
        assert_eq!(fit_default_geometry((1280, 720), (110, 60, 940, 620), 56, 0, 12).3, 620);
        // A window authored partly off-screen is pulled in,
        // size preserved when it fits.
        assert_eq!(fit_default_geometry((1280, 800), (1100, 700, 360, 300), 56, 92, 12),
                   (908, 408, 360, 300));
        // Degenerate screens never produce a 0/negative size.
        let (_, _, w, h) = fit_default_geometry((200, 150), (90, 60, 940, 620), 56, 92, 12);
        assert!(w >= 1 && h >= 1 && w <= 200 && h <= 150);
    }

    #[test]
    fn scrollbar_thumb_alpha_meets_non_text_contrast() {
        // R36: blended text_secondary at SCROLLBAR_THUMB_ALPHA
        // must clear 3:1 against surface/menu in both builtin
        // modes (0.7 was 2.77:1 light, menu 0.45 was 1.85:1).
        for mode in ["light", "dark"] {
            let c = markhor_theme::Theme::builtin(mode).colors;
            let fg = c.c(&c.text_secondary);
            for bg_hex in [&c.surface, &c.menu_background, &c.background] {
                let bg = c.c(bg_hex);
                let a = SCROLLBAR_THUMB_ALPHA;
                let blended = format!("#{:02x}{:02x}{:02x}",
                    ((fg.0 * a + bg.0 * (1.0 - a)) * 255.0).round() as u8,
                    ((fg.1 * a + bg.1 * (1.0 - a)) * 255.0).round() as u8,
                    ((fg.2 * a + bg.2 * (1.0 - a)) * 255.0).round() as u8);
                let r = markhor_theme::contrast_ratio(&blended, bg_hex);
                assert!(r >= 3.0, "{mode} thumb {blended} on {bg_hex} = {r:.2}");
            }
        }
    }

    #[test]
    fn scrollbar_thumb_drag_and_click_math() {
        // Thumb: visible fraction of the track, proportional
        // position, 28 px floor, full track when no overflow.
        assert_eq!(scrollbar_thumb(112, 440, 440, 1096, 0), (112, 126));
        assert_eq!(scrollbar_thumb(112, 440, 440, 1096, 1096), (426, 126));
        // No overflow, no thumb (2026-12-19): a full-track
        // thumb here painted a scrollbar down empty lists.
        assert_eq!(scrollbar_thumb(112, 440, 440, 0, 0), (112, 0));
        assert_eq!(scrollbar_thumb(112, 440, 440, -30, 0), (112, 0));
        assert_eq!(scrollbar_thumb(112, 0, 440, 100, 0), (112, 0));
        assert_eq!(scrollbar_thumb(0, 400, 100, 100_000, 0).1, 28);
        // Drag: grab offset preserved (no jump on grab or on
        // a plain click), 1:1 along the travel, clamped.
        // Track 112..552, thumb 126 tall, travel 314, max 1096:
        // grabbed 63 px into the thumb at scroll 0.
        assert_eq!(scrollbar_drag_scroll(175, 63, 112, 440, 126, 1096), 0);
        assert_eq!(scrollbar_drag_scroll(332, 63, 112, 440, 126, 1096), 548);
        assert_eq!(scrollbar_drag_scroll(489, 63, 112, 440, 126, 1096), 1096);
        assert_eq!(scrollbar_drag_scroll(9999, 63, 112, 440, 126, 1096), 1096);
        assert_eq!(scrollbar_drag_scroll(-9999, 63, 112, 440, 126, 1096), 0);
        assert_eq!(scrollbar_drag_scroll(300, 10, 112, 440, 126, 0), 0);
        // Round-trip: dragging to the painted thumb position
        // of a scroll offset returns that offset (±1 rounding).
        let (ty, th) = scrollbar_thumb(112, 440, 440, 1096, 548);
        assert!((scrollbar_drag_scroll(ty + 63, 63, 112, 440, th, 1096) - 548).abs() <= 1);
        // Track click: position jumps proportionally, page
        // pages towards the click, both clamped.
        assert_eq!(scrollbar_click_scroll(332, 112, 440, 0, 1096, 500, true), 548);
        assert_eq!(scrollbar_click_scroll(500, 112, 440, 0, 1096, 500, false), 500);
        assert_eq!(scrollbar_click_scroll(120, 112, 440, 900, 1096, 500, false), 400);
        assert_eq!(scrollbar_click_scroll(551, 112, 440, 900, 1096, 500, false), 1096);
        assert_eq!(scrollbar_click_scroll(300, 112, 440, 0, 0, 500, true), 0);
        // Visibility token: when-scrolling hides after
        // 1.2 s idle, never while dragging; others show.
        assert!(scrollbar_shown("automatic", false, 999_999));
        assert!(scrollbar_shown("always", false, 999_999));
        assert!(scrollbar_shown("when-scrolling", false, 1199));
        assert!(!scrollbar_shown("when-scrolling", false, 1200));
        assert!(scrollbar_shown("when-scrolling", true, 999_999));
    }

    #[test]
    fn civil_math_roundtrips() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(weekday(1970, 1, 1), 3); // Thursday
        let d = civil_from_days(days_from_civil(2026, 12, 9));
        assert_eq!((d.y, d.m, d.d), (2026, 12, 9));
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(parse_date("2026-12-09"), Some(Date { y: 2026, m: 12, d: 9 }));
        assert_eq!(parse_date("2026-13-01"), None);
        assert_eq!(parse_time("23:59"), Some((23, 59)));
        assert_eq!(parse_time("24:00"), None);
    }

    #[test]
    fn edit_line_edits_at_cursor() {
        let mut s = "helo".to_string();
        let mut c = 2usize;
        assert!(edit_line(&mut s, &mut c, &Key::Char('l')));
        assert_eq!(s, "hello");
        assert!(edit_line(&mut s, &mut c, &Key::Backspace));
        assert_eq!(s, "helo");
        edit_line(&mut s, &mut c, &Key::End);
        assert!(edit_line(&mut s, &mut c, &Key::Char('!')));
        assert_eq!(s, "helo!");
        // R21: char-count cursor on multi-byte text must
        // clamp to a boundary, never panic mid-codepoint.
        let mut u = "\u{627}\u{644}\u{633}\u{644}\u{627}\u{645}".to_string();
        let mut uc = u.chars().count(); // the Minder bug shape
        assert!(edit_line(&mut u, &mut uc, &Key::Backspace));
        assert!(u.is_char_boundary(uc.min(u.len())));
        let mut oc = 999usize;
        assert!(edit_line(&mut u, &mut oc, &Key::Char('x')));
    }

    #[test]
    fn ellipsize_middle_keeps_head_and_tail() {
        let measure = |s: &str| s.chars().count() as f64 * 10.0;
        // Fits: unchanged.
        assert_eq!(ellipsize_middle("/home/a.mkv", 200.0, &measure), "/home/a.mkv");
        // Overflow: head + … + tail, measured to fit, filename kept.
        let out = ellipsize_middle("/home/alex/Videos/fixture.mkv", 150.0, &measure);
        assert!(measure(&out) <= 150.0, "{out}");
        assert_eq!(out, "/home/a…ure.mkv");
        assert!(out.contains('…'), "{out}");
        // Degenerate width: just the ellipsis.
        assert_eq!(ellipsize_middle("abcdef", 5.0, &measure), "…");
    }

    #[test]
    fn form_label_column_grows_and_clamps() {
        // v0.0.175: default text keeps the old fixed
        // column exact (floor wins over the measured
        // label + spacing_md gap); font_size 17 labels
        // grow the column past the floor; a narrow pane
        // clamps it so the field keeps
        // form_field_min_width and labels ellipsise.
        let m = Metrics::default();
        assert_eq!((m.spacing_md, m.form_field_min_width), (12, 160));
        // Contacts at defaults: widest label ~68 px in a
        // 548 px editor pane -> the old 110 column.
        let g = form_label_column_geom(68.0, 548, m.contacts_label_column_min_width, &m);
        assert_eq!((g.col, g.label_max, g.field_w), (110, 98, 438));
        // Calendar at defaults: old 96 column exact.
        let g = form_label_column_geom(72.0, 416, m.calendar_label_column_min_width, &m);
        assert_eq!((g.col, g.label_max, g.field_w), (96, 84, 320));
        // font_size 17: "First name" ~105 px -> column
        // 105 + 12 gap, label clear of the field.
        let g = form_label_column_geom(105.0, 548, m.contacts_label_column_min_width, &m);
        assert_eq!((g.col, g.label_max, g.field_w), (117, 105, 431));
        assert!(g.label_max >= g.widest);
        // Narrow pane: column clamps, field keeps its
        // 160 px minimum, label_max < widest (ellipsise).
        let g = form_label_column_geom(105.0, 212, m.contacts_label_column_min_width, &m);
        assert_eq!((g.col, g.label_max, g.field_w), (52, 40, 160));
        assert!(g.label_max < g.widest);
        // Degenerate panes never go negative.
        for avail in [-50, 0, 40, 160] {
            let g = form_label_column_geom(105.0, avail, 110, &m);
            assert!(g.col >= 0 && g.label_max >= 0 && g.field_w >= 0, "{avail} {g:?}");
            assert!(g.col <= avail.max(0), "{avail} {g:?}");
        }
        // No-overlap invariant sweep: label box + gap
        // never crosses the field, column + field fills
        // the pane, and the field minimum holds
        // whenever the pane can afford it.
        for avail in (0..=900).step_by(7) {
            for widest in [0.0, 40.0, 68.0, 105.0, 200.0] {
                let g = form_label_column_geom(widest, avail, 110, &m);
                assert!(g.label_max + m.spacing_md <= g.col || g.col < m.spacing_md,
                    "avail {avail} widest {widest} {g:?}");
                assert_eq!(g.col + g.field_w, avail, "avail {avail} {g:?}");
                if avail >= m.form_field_min_width {
                    assert!(g.field_w >= m.form_field_min_width, "avail {avail} {g:?}");
                }
                if avail >= 110 + m.form_field_min_width && widest <= 98.0 {
                    assert_eq!(g.col, 110, "avail {avail} widest {widest} {g:?}");
                }
            }
        }
        // Real measurement: the Contacts labels at
        // font_size 17 measure wider than the old fixed
        // column's label box (98), so the column must
        // grow; at the default size they fit the floor.
        let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 800, 60).unwrap();
        let ctx = cairo::Context::new(&surface).unwrap();
        let labels = ["First name", "Last name", "Company", "Birthday", "Address"];
        let g = form_label_column(&ctx, &labels, 548, m.contacts_label_column_min_width, &m);
        assert_eq!(g.col, 110, "default geometry unchanged: {g:?}");
        assert!(g.widest <= g.label_max, "{g:?}");
        let mut large = m.clone();
        large.font_size = 17.0;
        let g = form_label_column(&ctx, &labels, 548, large.contacts_label_column_min_width, &large);
        assert!(g.col > 110, "large text must grow the column: {g:?}");
        assert!(g.label_max >= g.widest, "label clear of field: {g:?}");
        assert_eq!(g.col, g.widest + large.spacing_md, "{g:?}");
    }

    #[test]
    fn bounded_button_row_shrinks_inside_pane() {
        // v0.0.176: a fitting row keeps its exact
        // measured widths; an overflowing row (the
        // Contacts footer at 560 wide / font_size 17:
        // Save/Delete/Export vCard/Add Photo measured
        // ~62/78/124/110 in a 212 px editor pane)
        // shrinks inside the pane with every button
        // still present and clickable.
        let m = Metrics::default();
        assert_eq!((m.spacing_sm, m.button_min_width), (8, 48));
        let fits = [52, 64, 96, 88];
        assert_eq!(bounded_button_row(&fits, 552, &m), fits.to_vec());
        // Exact fit (widths + 3 gaps == pane) unchanged.
        assert_eq!(bounded_button_row(&fits, 324, &m), fits.to_vec());
        let narrow = bounded_button_row(&[62, 78, 124, 110], 212, &m);
        assert_eq!(narrow.len(), 4);
        assert_eq!(narrow.iter().sum::<i32>() + 3 * m.spacing_sm, 212, "{narrow:?}");
        assert!(narrow.iter().all(|w| *w > 0), "{narrow:?}");
        // Widest stays widest (proportional, not equalised).
        assert!(narrow[2] > narrow[3] && narrow[3] > narrow[1] && narrow[1] > narrow[0],
            "{narrow:?}");
        // Floor held while affordable: a tiny first
        // button is raised to button_min_width, taken
        // from the widest.
        let floored = bounded_button_row(&[20, 200, 200], 300, &m);
        assert_eq!(floored[0], m.button_min_width, "{floored:?}");
        assert_eq!(floored.iter().sum::<i32>() + 2 * m.spacing_sm, 300);
        // Five buttons (photo present) in the narrow
        // pane: floors unaffordable, bound still wins.
        let five = bounded_button_row(&[62, 78, 124, 128, 142], 212, &m);
        assert_eq!(five.iter().sum::<i32>() + 4 * m.spacing_sm, 212, "{five:?}");
        assert!(five.iter().all(|w| *w > 0), "{five:?}");
        // Degenerate panes never go negative or overflow.
        for avail in [-50, 0, 10, 24, 40] {
            let out = bounded_button_row(&[62, 78, 124, 110], avail, &m);
            assert!(out.iter().all(|w| *w >= 0), "avail {avail} {out:?}");
            assert!(out.iter().sum::<i32>() + 3 * m.spacing_sm <= avail.max(3 * m.spacing_sm),
                "avail {avail} {out:?}");
        }
        assert!(bounded_button_row(&[], 212, &m).is_empty());
        // Invariant sweep: the row always ends inside
        // the pane, and fitting rows are untouched.
        for avail in (0..=900).step_by(7) {
            for widths in [&[52, 64, 96, 88][..], &[62, 78, 124, 110][..],
                           &[64, 78, 112][..], &[20, 200, 200][..]] {
                let out = bounded_button_row(widths, avail, &m);
                let gaps = m.spacing_sm * (widths.len() as i32 - 1);
                if avail >= gaps {
                    assert!(out.iter().sum::<i32>() + gaps <= avail,
                        "avail {avail} {widths:?} -> {out:?}");
                }
                if widths.iter().sum::<i32>() + gaps <= avail {
                    assert_eq!(out, widths.to_vec(), "avail {avail}");
                }
            }
        }
    }

    #[test]
    fn heading_box_ellipsises_inside_its_box() {
        // v0.0.172: a long data-driven heading must use
        // at most max_w; a short one keeps its natural
        // width; a degenerate box draws nothing.
        let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 800, 60).unwrap();
        let ctx = cairo::Context::new(&surface).unwrap();
        let m = Metrics::default();
        let t = Theme::builtin("light");
        let long = "Alexandra Extremely Long Contact Name That Overflows The Editor Pane";
        let used = heading_box(&ctx, 0, 0, 200, &m, &t, long);
        assert!(used > 0.0 && used <= 200.0, "used {used}");
        let (natural, _) = markhor_render::text_size(&ctx, &m.font_family, m.title_font_size, markhor_render::Weight::Bold, long);
        assert!(natural > 200.0, "fixture must overflow: {natural}");
        let short = heading_box(&ctx, 0, 30, 400, &m, &t, "Ada");
        let (ada, _) = markhor_render::text_size(&ctx, &m.font_family, m.title_font_size, markhor_render::Weight::Bold, "Ada");
        assert!((short - ada).abs() <= 1.0, "short {short} natural {ada}");
        assert_eq!(heading_box(&ctx, 0, 0, 0, &m, &t, long), 0.0);
        assert_eq!(heading_box(&ctx, 0, 0, -50, &m, &t, long), 0.0);
    }

    #[test]
    fn keymap_numlock_selects_keypad_digits() {
        // One keycode (min 8): KP_End / KP_1 levels.
        let km = Keymap { min_keycode: 8, per: 2,
            keysyms: vec![0xff9c, 0xffb1] };
        assert_eq!(km.decode(8, 0), Some(Key::End));
        assert_eq!(km.decode(8, 0x10), Some(Key::Char('1')));
        // Shift+NumLock inverts back to navigation.
        assert_eq!(km.decode(8, 0x11), Some(Key::End));
    }

    #[test]
    fn decode_key_maps_letters_and_shift() {
        assert_eq!(decode_key(38, 0), Some(Key::Char('a')));
        assert_eq!(decode_key(38, 1), Some(Key::Char('A')));
        assert_eq!(decode_key(10, 1), Some(Key::Char('!')));
        assert_eq!(decode_key(22, 0), Some(Key::Backspace));
        assert_eq!(decode_key(36, 0), Some(Key::Enter));
    }

    #[test]
    fn keysym_key_arrows_keypad_and_printable() {
        // v0.0.224 Moonlight arrows: keysyms, incl. keypad
        // variants an RDP layout may send.
        assert_eq!(keysym_key(0xff52), Some(Key::Up));
        assert_eq!(keysym_key(0xff54), Some(Key::Down));
        assert_eq!(keysym_key(0xff97), Some(Key::Up));
        assert_eq!(keysym_key(0xff99), Some(Key::Down));
        assert_eq!(keysym_key(0xff0d), Some(Key::Enter));
        assert_eq!(keysym_key(0xff8d), Some(Key::Enter));
        assert_eq!(keysym_key(0xff1b), Some(Key::Escape));
        assert_eq!(keysym_key(0xff08), Some(Key::Backspace));
        assert_eq!(keysym_key(0xff55), Some(Key::PageUp));
        assert_eq!(keysym_key(0x61), Some(Key::Char('a')));
        assert_eq!(keysym_key(0x41), Some(Key::Char('A')));
        assert_eq!(keysym_key(0xffb3), Some(Key::Char('3')));
        assert_eq!(keysym_key(0xffe1), None); // Shift_L
        // S12-013 accents: Latin-1, Unicode keysym, dead keys.
        assert_eq!(keysym_key(0xe9), Some(Key::Char('é')));
        // R29 legacy script keysyms (keysymdef.h offsets):
        // Arabic alef, Hebrew aleph, Greek alpha, Cyrillic a.
        assert_eq!(keysym_key(0x05c7), Some(Key::Char('\u{627}')));
        assert_eq!(keysym_key(0x05c8), Some(Key::Char('\u{628}')));
        assert_eq!(keysym_key(0x0ce0), Some(Key::Char('\u{5d0}')));
        assert_eq!(keysym_key(0x07e1), Some(Key::Char('\u{3b1}')));
        assert_eq!(keysym_key(0x06c1), Some(Key::Char('\u{430}')));
        // Urdu-specific letters arrive as Unicode keysyms.
        assert_eq!(keysym_key(0x0100_06af), Some(Key::Char('\u{6af}')));
        assert_eq!(keysym_key(0x0100_010d), Some(Key::Char('č')));
        assert_eq!(compose_dead('\u{0301}', 'e'), Some('é'));
        assert_eq!(compose_dead('\u{0308}', 'u'), Some('ü'));
        assert_eq!(compose_dead('\u{0303}', 'n'), Some('ñ'));
        assert_eq!(compose_dead('\u{030c}', 'z'), Some('ž'));
        assert_eq!(compose_dead('\u{0301}', '1'), None);
        // Remapped keymap: detail 200 is Up, detail 111 is
        // 'a' — decode follows the keysym, not evdev.
        let mut keysyms = vec![0u32; 256];
        keysyms[200] = 0xff52;
        keysyms[111] = 0x61;
        let km = Keymap { min_keycode: 0, per: 1, keysyms };
        assert_eq!(km.decode(200, 0), Some(Key::Up));
        assert_eq!(km.decode(111, 0), Some(Key::Char('a')));
        // Unmapped detail falls back to the evdev table.
        assert_eq!(km.decode(116, 0), Some(Key::Down));
    }
}

/// Global menus (v0.0.12 item N5). Transport choice (documented
/// in docs/PLAN-V4-ECOSYSTEM.md): an X property, not D-Bus —
/// every Markhor component already speaks X properties, there is no
/// session-bus service to keep alive, and the panel can read the
/// focused window's menu synchronously. The app publishes its
/// menu tree as JSON in `_MARKHOR_APP_MENU` (UTF8_STRING) on its main
/// window; the panel renders it in the menu bar; a click comes
/// back as a `_MARKHOR_MENU_ACTION` ClientMessage with
/// data32 = [menu_index, item_index, 0, 0, 0], which the app
/// maps back to the action string it registered.
pub mod appmenu {
    use super::Conn;
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{AtomEnum, ClientMessageEvent, ConnectionExt as _, PropMode};
    use x11rb::protocol::Event;
    

    /// (menu title, [(item label, action), ...]). A label of
    /// "-" is a separator. The app menu (About/Hide/Quit) and
    /// the Window menu are owned by the panel — publish only
    /// File/Edit/View/Help-style menus here.
    pub type Menus = Vec<(String, Vec<(String, String)>)>;

    fn atom(conn: &Conn, name: &[u8]) -> Option<u32> {
        conn.intern_atom(false, name)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.atom)
    }

    /// Menu tree as the panel reads it. `enabled` is asked
    /// per ACTION string (S5-011/012/013: publish used to
    /// send enabled=true for everything but separators, so
    /// Undo/Put Back/Restore/Delete Forever were live with
    /// nothing to act on). Separators are never enabled.
    pub fn menus_json(menus: &Menus, enabled: &dyn Fn(&str) -> bool) -> String {
        let items: Vec<serde_json::Value> = menus
            .iter()
            .map(|(title, items)| {
                serde_json::json!({
                    "title": title,
                    "items": items.iter().map(|(label, action)| {
                        serde_json::json!({"label": label, "action": action,
                            "enabled": label != "-" && enabled(action)})
                    }).collect::<Vec<_>>(),
                })
            })
            .collect();
        serde_json::json!({"menus": items}).to_string()
    }

    thread_local! {
        /// Last tree published per window, so apps may call
        /// publish_state every loop tick and only real state
        /// changes touch the X property.
        static LAST: std::cell::RefCell<std::collections::HashMap<u32, String>> =
            std::cell::RefCell::new(std::collections::HashMap::new());
    }

    /// Publish (or republish, when items change) the menu
    /// tree, every item enabled. Apps with selection state
    /// use [`publish_state`] instead.
    pub fn publish(conn: &Conn, win: u32, menus: &Menus) {
        publish_state(conn, win, menus, &|_| true);
    }

    /// [`publish`] with real per-action enabled state. The
    /// panel already dims disabled items, refuses their
    /// activation and skips them in keyboard navigation.
    pub fn publish_state(conn: &Conn, win: u32, menus: &Menus,
                         enabled: &dyn Fn(&str) -> bool) {
        let text = menus_json(menus, enabled);
        let unchanged = LAST.with(|l| {
            let mut l = l.borrow_mut();
            if l.get(&win) == Some(&text) { true }
            else { l.insert(win, text.clone()); false }
        });
        if unchanged { return; }
        let Some(prop) = atom(conn, b"_MARKHOR_APP_MENU") else { return };
        let Some(utf8) = atom(conn, b"UTF8_STRING") else { return };
        let _ = conn.change_property(
            PropMode::REPLACE,
            win,
            prop,
            utf8,
            8,
            text.len() as u32,
            text.as_bytes(),
        );
        let _ = conn.flush();
    }

    /// If `event` is a panel menu activation for this app,
    /// return the action string the app registered for it.
    pub fn action_for(conn: &Conn, menus: &Menus, event: &Event) -> Option<String> {
        let Event::ClientMessage(e) = event else { return None };
        let ty = atom(conn, b"_MARKHOR_MENU_ACTION")?;
        if e.type_ != ty {
            return None;
        }
        let data = e.data.as_data32();
        let (mi, ii) = (data[0] as usize, data[1] as usize);
        menus.get(mi)?.1.get(ii).map(|(_, action)| action.clone())
    }

    /// Convenience for app event loops: handle the event and
    /// return the ClientMessage in the shape action_for wants.
    pub fn as_client_message(event: &Event) -> Option<&ClientMessageEvent> {
        match event {
            Event::ClientMessage(e) => Some(e),
            _ => None,
        }
    }

    pub fn _unused(_: AtomEnum) {}
}

#[cfg(test)]
mod appmenu_state_tests {
    #[test]
    fn disabled_actions_and_separators_publish_disabled() {
        let menus = vec![("File".to_string(), vec![
            ("Open".to_string(), "open".to_string()),
            ("-".to_string(), "".to_string()),
            ("Undo".to_string(), "undo".to_string()),
        ])];
        let v: serde_json::Value = serde_json::from_str(
            &super::appmenu::menus_json(&menus, &|a| a != "undo")).unwrap();
        let items = &v["menus"][0]["items"];
        assert_eq!(items[0]["enabled"], true);
        assert_eq!(items[1]["enabled"], false);
        assert_eq!(items[2]["enabled"], false);
    }
}

#[cfg(test)]
mod wm_delete_tests {
    #[test]
    fn only_the_real_icccm_message_closes() {
        // WM_PROTOCOLS=10, WM_DELETE_WINDOW=11, WM_TAKE_FOCUS=12.
        assert!(super::is_wm_delete(10, 11, 10, 11));
        assert!(!super::is_wm_delete(10, 12, 10, 11)); // take-focus
        assert!(!super::is_wm_delete(99, 11, 10, 11)); // other message
        assert!(!super::is_wm_delete(0, 0, 0, 0));     // atoms unresolved
    }
}

#[cfg(test)]
mod json_store_tests {
    #[test]
    fn save_json_atomic_roundtrip_and_corrupt_preserved() {
        let dir = std::env::temp_dir().join(format!("markhor-json-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("store.json");
        assert!(super::save_json(&path, &serde_json::json!({"a": 1})));
        assert_eq!(super::load_json(&path)["a"], 1);
        // No temp litter left beside the store.
        let names: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten()
            .map(|e| e.file_name().to_string_lossy().to_string()).collect();
        assert_eq!(names, vec!["store.json".to_string()], "{:?}", names);
        // Torn write: preserved, reads empty, original copy intact.
        std::fs::write(&path, "{\"a\": 1, \"b\":").unwrap();
        assert!(super::load_json(&path).is_null());
        let preserved = dir.join("store.json.corrupt");
        assert_eq!(std::fs::read_to_string(&preserved).unwrap(), "{\"a\": 1, \"b\":");
        // A later save must not destroy the preserved copy.
        assert!(super::save_json(&path, &serde_json::json!({"a": 2})));
        assert_eq!(std::fs::read_to_string(&preserved).unwrap(), "{\"a\": 1, \"b\":");
        // Save into a path whose parent is a file: honest false.
        let bad = path.join("child.json");
        assert!(!super::save_json(&bad, &serde_json::json!({})));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
