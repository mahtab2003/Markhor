// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared context menu (item I1): ONE macOS-styled popup menu
//! component for every Markhor app — frosted card on the shared
//! popup-margin pattern (item K1), token radius/shadow/type,
//! separators, submenus, checkmarks, genuine disabled states,
//! and keyboard navigation (Up/Down/Right/Left/Return/Escape,
//! using the same raw keycodes the rest of the DE assumes).
//!
//! Integration: the host app owns the X connection and its event
//! loop. On a right-click it calls `ContextMenu::open(...)`;
//! while a menu is open the host routes every event through
//! `handle_event` FIRST and acts on the returned outcome:
//!   - Outcome::Action(id) — the user chose an enabled item;
//!   - Outcome::Closed — dismissed (Esc / outside click /
//!     activation consumed); the host should redraw itself.
//! Item heights, padding and typography come from the theme
//! metrics, identical to the panel menus, so every context menu
//! in the system is pixel-family with them (and covered by the
//! popup-geometry proof's invariants).

use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;

use markhor_theme::{LiveTheme, Metrics, MotionKind, Theme};

use crate::Entrance;

type Conn = markhor_x11::Conn;

#[derive(Clone, Debug)]
pub struct MenuItem {
    pub label: String,
    pub action: String,
    pub enabled: bool,
    pub checked: bool,
    pub submenu: Vec<MenuItem>,
}

/// R221 global keyboard hints: one shortcut spelling.
/// Markhor maps macOS Cmd shortcuts to Ctrl
/// (markhor-core keybindings), so no surface may
/// advertise "Cmd+T" on a Linux keyboard. Menus
/// normalised since S12-001, but submenu labels
/// bypassed it and non-menu hints still said Cmd+O
/// (Files preview) / Cmd+I (Photos tooltip), and
/// modifier order drifted (Shift+Ctrl+Delete).
pub fn normalize_shortcut_label(label: &str) -> String {
    label.replace("Cmd/Ctrl+", "Ctrl+")
        .replace("Ctrl/Cmd+", "Ctrl+")
        .replace("Cmd+", "Ctrl+")
        .replace("Shift+Ctrl+", "Ctrl+Shift+")
}

/// R257 global menu check label for the flat appmenu
/// protocol (label/action pairs, no checked flag):
/// one " ✓" suffix spelling. Context menus use
/// MenuItem::checked's real checkmark column instead.
/// Files hand-wrote the suffix six times and left the
/// current view mode + No Grouping unmarked entirely;
/// Stickies had its own copy of the closure.
pub fn checked_label(label: &str, on: bool) -> String {
    if on { format!("{label} \u{2713}") } else { label.to_string() }
}

impl MenuItem {
    pub fn new(label: &str, action: &str) -> Self {
        MenuItem { label: normalize_shortcut_label(label), action: action.into(), enabled: true, checked: false, submenu: Vec::new() }
    }
    pub fn disabled(label: &str, action: &str) -> Self {
        MenuItem { enabled: false, ..MenuItem::new(label, action) }
    }
    pub fn checked(label: &str, action: &str, on: bool) -> Self {
        MenuItem { checked: on, ..MenuItem::new(label, action) }
    }
    pub fn submenu(label: &str, items: Vec<MenuItem>) -> Self {
        MenuItem { label: normalize_shortcut_label(label), action: String::new(), enabled: true, checked: false, submenu: items }
    }
    pub fn separator() -> Self {
        MenuItem::new("-", "")
    }
    fn is_sep(&self) -> bool {
        self.label == "-"
    }
    fn row_h(&self, m: &Metrics) -> i32 {
        if self.is_sep() { m.menu_separator_height.max(1) } else { m.menu_item_height }
    }
}

pub enum Outcome {
    /// Still open; the event was consumed by the menu.
    Consumed,
    /// An enabled leaf item was chosen.
    Action(String),
    /// The menu closed without a choice.
    Closed,
    /// Not a menu event; the host should handle it normally.
    Ignored,
}

struct OpenMenu {
    win: Window,
    items: Vec<MenuItem>,
    /// Card rect in ROOT coordinates (the window is the card
    /// plus the popup margin on every side).
    card_x: i32,
    card_y: i32,
    card_w: i32,
    card_h: i32,
    /// v0.0.173 bounded menu: content_h is the full item
    /// stack, view_h the visible slice inside the card
    /// (card_h - 2*menu_padding_y), scroll the px offset of
    /// the slice, max_scroll = content_h - view_h (>= 0).
    /// Short menus have max_scroll == 0 and never scroll.
    view_h: i32,
    max_scroll: i32,
    scroll: i32,
    hover: i32,
    #[allow(dead_code)] // carried data, read by tests/debug paths
    parent_item: i32, // -1 for the root menu
    /// Effective popup margin for THIS level: the token margin
    /// normally, 0 when the compositor is off (item I5) — an
    /// uncomposited ARGB margin renders black, so comp-off
    /// menus hug the card and lean on their border instead of
    /// the shadow.
    mg: i32,
    /// v0.0.19 entrance motion for this level (MotionKind::Menu).
    entrance: Entrance,
    /// v0.0.40 retained scene for this level (backdrop/shadow +
    /// card + per-item nodes, as panel dropdowns in v0.0.39).
    scene: markhor_render::scene::Scene,
    prev_alpha: f64,
    /// v0.0.224 scrollbar thumb drag (grab, track_y,
    /// track_h, thumb_h, max_scroll; window coords) +
    /// last scroll instant. The thumb was painted since
    /// v0.0.173 but pressing it activated/dismissed
    /// like a row.
    sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_scroll: std::time::Instant,
}

pub struct ContextMenu {
    screen: usize,
    root: Window,
    visual: Visualid,
    colormap: Colormap,
    theme: LiveTheme,
    stack: Vec<OpenMenu>,
    /// v0.0.224 server keymap snapshot (RDP layouts are
    /// not evdev). Batch B: cached across opens and
    /// refreshed at most every 5 s — reloading the full
    /// keyboard mapping on every menu open was a round-trip
    /// storm on the click path.
    keymap: Option<crate::Keymap>,
    keymap_at: Option<std::time::Instant>,
    /// Batch B: atoms interned once (Atoms::load is ~40
    /// sequential intern_atom round-trips; open + mark_above
    /// + push_level each reloaded them per menu).
    atoms: Option<markhor_x11::Atoms>,
    /// Batch B: measured menu sizes by content+font key, so
    /// reopening the same menu does not re-measure every
    /// label with cairo. Bounded; cleared when full.
    size_cache: Vec<(String, (i32, i32))>,
    /// Atom for the entrance tick ClientMessage (see
    /// spawn_entrance_ticks); interned once.
    tick_atom: Atom,
    popup_type_atom: Atom,
    /// Item P8: we hold the pointer grab while open, so an
    /// outside click reaches the host and dismisses (consumed)
    /// instead of leaking to whatever window sits beneath.
    grabbed: bool,
    /// R5: input focus before the first level opened.
    /// push_level set_input_focus()s the menu window and
    /// close_all destroyed it, so focus reverted to root
    /// and the host app silently lost the keyboard until
    /// the next click (window-switch input loss class).
    prev_focus: Option<Window>,
    /// R5 type-ahead (panel menus had it, context menus
    /// did not): buffer + last keystroke, 800 ms window.
    type_buf: (String, std::time::Instant),
}

/// Width of the reserved checkmark column (v0.0.31): reserved
/// for EVERY item, checked or not, so labels share one left
/// edge instead of shifting when a check appears.
fn check_col(m: &Metrics) -> f64 {
    (m.menu_font_size * 0.9).ceil()
}

/// R208 global menu row: ONE row geometry for context
/// menus and panel dropdowns. They had drifted: appkit
/// bubble inset 4 / height item-2 / text at 30 (check
/// column), panel bubble inset menu_padding_y (5) /
/// full item height / text at menu_padding_x (14) drawn
/// UNBOUNDED (long Wi-Fi SSID labels painted past the
/// card edge). Both now lay out through here: bubble
/// from list_row_layout, text ellipsised into
/// text_max_w. `check` reserves the checkmark column
/// (context menus); panel menus pass false.
pub fn menu_row_layout(m: &Metrics, card_w: f64, y: f64, h: f64, check: bool)
    -> markhor_render::RowLayout {
    markhor_render::list_row_layout(m, 0.0, y, card_w, h, check, check_col(m))
}

/// Width a menu card must add around a measured label:
/// text_x + right selection inset + bubble inset
/// (+ chevron room handled by caller). Shared by both
/// menu families' size measurement.
pub fn menu_label_extra_w(m: &Metrics, check: bool) -> f64 {
    let probe = menu_row_layout(m, 1000.0, 0.0, m.menu_item_height as f64, check);
    probe.text_x + markhor_render::text_inset_x(m) + probe.bubble_x
}

fn menu_size(items: &[MenuItem], m: &Metrics, theme: &Theme) -> (i32, i32) {
    let surf = markhor_render::new_surface(4, 4);
    let ctx = cairo::Context::new(&surf).unwrap();
    let mut w = m.menu_min_width;
    // Row geometry from the shared layout: label starts at
    // text_x, and the right selection inset (+ chevron room)
    // must remain after it.
    let probe = menu_row_layout(m, 1000.0, 0.0, m.menu_item_height as f64, true);
    for item in items {
        if !item.is_sep() {
            let (tw, _) = markhor_render::text_size(&ctx, &m.font_family, m.menu_font_size, markhor_render::Weight::Normal, &item.label);
            let chevron = if item.submenu.is_empty() { 0.0 } else { m.spacing_md as f64 + check_col(m) };
            let extra = probe.text_x + markhor_render::text_inset_x(m) + probe.bubble_x + chevron;
            w = w.max(tw as i32 + extra.ceil() as i32);
        }
    }
    let _ = theme;
    // Content height only (no padding): the caller bounds it
    // to the screen via menu_view (v0.0.173).
    let h: i32 = items.iter().map(|i| i.row_h(m)).sum::<i32>();
    (w, h)
}

/// v0.0.173 bounded-menu geometry, shared by the appkit
/// context menu and the panel menubar dropdown (the two
/// surfaces that draw data-driven item stacks: Contacts
/// Group/Card menus, the Groups add-to-group submenu, Files
/// Open With, Music Add to Playlist, ...). Before this the
/// card height was the full stack: 40 groups made the
/// Contacts Group menu 44*26+9+10 = 1163 px and the Groups
/// submenu 1050 px on a 720 px screen, clamped to y=4 with
/// the rest off-screen and unreachable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuView {
    pub card_h: i32,
    pub view_h: i32,
    pub max_scroll: i32,
}

/// Cap a menu card to `avail_h` (screen space the caller
/// owns); the item viewport is what remains inside the
/// menu_padding_y at both ends. A menu that fits keeps its
/// exact old height and max_scroll == 0.
pub fn menu_view(content_h: i32, avail_h: i32, pad_y: i32) -> MenuView {
    let card_h = (content_h + 2 * pad_y).min(avail_h.max(2 * pad_y + 1));
    let view_h = (card_h - 2 * pad_y).max(0);
    MenuView { card_h, view_h, max_scroll: (content_h - view_h).max(0) }
}

/// R5 shared menu type-ahead: first enabled, non-separator
/// row whose label starts with `query` (case-insensitive),
/// searching from `from` and wrapping once. -1 = no match.
/// `rows` is (label, enabled) per row; "-" is a separator.
pub fn menu_type_ahead(rows: &[(&str, bool)], query: &str, from: i32) -> i32 {
    if query.is_empty() || rows.is_empty() {
        return -1;
    }
    let q = query.to_lowercase();
    let n = rows.len() as i32;
    for k in 0..n {
        let i = (from.max(0) + k).rem_euclid(n);
        let (label, enabled) = rows[i as usize];
        // R175: word-start match too ("out" -> Log Out),
        // the macOS menu type-ahead behaviour.
        if enabled && label != "-" {
            let low = label.to_lowercase();
            if low.starts_with(&q)
                || low.split_whitespace().any(|w| w.starts_with(&q)) {
                return i;
            }
        }
    }
    -1
}

/// Hit-test a card-relative y against row `heights` under a
/// scroll offset: -1 in the padding, past the viewport, or
/// on a separator row (`sep[i]`).
pub fn menu_item_at(heights: &[i32], sep: &[bool], pad_y: i32, view_h: i32, scroll: i32, card_y: i32) -> i32 {
    if card_y < pad_y || card_y >= pad_y + view_h {
        return -1;
    }
    let mut cur = pad_y - scroll;
    for (i, ih) in heights.iter().enumerate() {
        if card_y >= cur && card_y < cur + ih {
            return if sep.get(i).copied().unwrap_or(false) { -1 } else { i as i32 };
        }
        cur += ih;
    }
    -1
}

/// Smallest scroll change that fully reveals the row at
/// content `top`/`h` inside the viewport, clamped.
pub fn menu_reveal(scroll: i32, view_h: i32, top: i32, h: i32, max_scroll: i32) -> i32 {
    let mut s = scroll;
    if top < s {
        s = top;
    } else if top + h > s + view_h {
        s = top + h - view_h;
    }
    s.clamp(0, max_scroll.max(0))
}

/// Keyboard target over actionable flags: `delta` rows from
/// `cur`, wrapping for single steps (Up/Down, the long-
/// standing behaviour) and clamping for page/Home/End jumps
/// (delta magnitude > 1 or cur < 0). -1 when nothing is
/// actionable.
pub fn menu_step(actionable: &[bool], cur: i32, delta: i32) -> i32 {
    let n = actionable.len() as i32;
    if n == 0 || !actionable.iter().any(|a| *a) {
        return -1;
    }
    if delta == 1 || delta == -1 {
        let mut c = cur;
        for _ in 0..n {
            c = (c + delta).rem_euclid(n);
            if actionable[c as usize] {
                return c;
            }
        }
        return -1;
    }
    let mut c = (cur + delta).clamp(0, n - 1);
    let dir = if delta < 0 { -1 } else { 1 };
    while c >= 0 && c < n && !actionable[c as usize] {
        c += dir;
    }
    if c < 0 || c >= n {
        // Ran off the end past separators/disabled rows:
        // fall back to the nearest actionable row.
        c = (cur + delta).clamp(0, n - 1);
        while c >= 0 && c < n && !actionable[c as usize] {
            c -= dir;
        }
    }
    if c < 0 || c >= n { -1 } else { c }
}

/// Wheel delta in px for one notch (3 rows, the sidebar
/// convention: natural scrolling default button 4 moves
/// down, 5 up, via the scroll_factor token).
pub fn menu_wheel_delta(detail: u8, item_h: i32, scroll_factor: f64) -> i32 {
    let raw: f64 = if detail == 5 { 3.0 } else { -3.0 };
    (raw * item_h as f64 * scroll_factor) as i32
}

fn item_at(menu: &OpenMenu, m: &Metrics, win_y: i32) -> i32 {
    let heights: Vec<i32> = menu.items.iter().map(|i| i.row_h(m)).collect();
    let sep: Vec<bool> = menu.items.iter().map(|i| i.is_sep()).collect();
    menu_item_at(&heights, &sep, m.menu_padding_y, menu.view_h, menu.scroll, win_y - menu.mg)
}

/// Content-space top of row `idx`.
fn item_top(menu: &OpenMenu, m: &Metrics, idx: i32) -> i32 {
    menu.items.iter().take(idx.max(0) as usize).map(|i| i.row_h(m)).sum()
}

impl ContextMenu {
    pub fn new(screen: usize, root: Window, visual: Visualid, colormap: Colormap) -> Self {
        ContextMenu { screen, root, visual, colormap, theme: LiveTheme::new(), stack: Vec::new(), keymap: None, keymap_at: None, atoms: None, size_cache: Vec::new(), tick_atom: 0, popup_type_atom: 0, grabbed: false, prev_focus: None, type_buf: (String::new(), std::time::Instant::now()) }
    }

    pub fn is_open(&self) -> bool {
        !self.stack.is_empty()
    }

    /// Cached atoms (interned on first use only).
    fn atoms(&mut self, conn: &Conn) -> Option<markhor_x11::Atoms> {
        if self.atoms.is_none() {
            self.atoms = markhor_x11::Atoms::load(conn).ok();
        }
        self.atoms.clone()
    }

    /// Cached keymap, refreshed at most every 5 s so a
    /// layout switch still lands quickly without paying the
    /// mapping reload on every open.
    fn refresh_keymap(&mut self, conn: &Conn) {
        let stale = self.keymap_at
            .map(|t| t.elapsed() > std::time::Duration::from_secs(5))
            .unwrap_or(true);
        if self.keymap.is_none() || stale {
            self.keymap = crate::Keymap::load(conn);
            self.keymap_at = Some(std::time::Instant::now());
        }
    }

    /// menu_size through the content cache.
    fn cached_menu_size(&mut self, items: &[MenuItem], m: &Metrics) -> (i32, i32) {
        let mut key = format!("{}|{}|{}|{}|", m.font_family, m.menu_font_size, m.menu_min_width, m.menu_item_height);
        for it in items {
            key.push_str(&it.label);
            key.push(if it.submenu.is_empty() { '\u{1}' } else { '\u{2}' });
        }
        if let Some((_, size)) = self.size_cache.iter().find(|(k, _)| *k == key) {
            return *size;
        }
        let size = menu_size(items, m, &self.theme.theme);
        if self.size_cache.len() >= 64 {
            self.size_cache.clear();
        }
        self.size_cache.push((key, size));
        size
    }

    /// Advance the entrance animation one frame. Hosts with
    /// a tick loop may call this; hosts without one still
    /// animate via the tick ClientMessages spawned on open
    /// (handle_event consumes them). Returns true while any
    /// level is still animating. Batch B: this replaces the
    /// old push_level sleep loop that froze input for the
    /// whole entrance duration on every menu open.
    pub fn tick(&mut self, conn: &Conn) -> bool {
        let animating = self.stack.iter().any(|l| l.entrance.active());
        if animating {
            self.draw_top(conn);
            let _ = conn.flush();
        }
        self.stack.iter().any(|l| l.entrance.active())
    }

    /// Spawn the entrance ticker: a short-lived thread with
    /// its own X connection sending tick ClientMessages to
    /// the menu window at the frame interval until the
    /// entrance settles. The host's normal event routing
    /// delivers them to handle_event, which redraws — so
    /// every existing host animates without a tick contract
    /// and the UI thread never sleeps. A tick for a closed
    /// menu is ignored by handle_event (stack empty / window
    /// gone).
    fn spawn_entrance_ticks(&mut self, conn: &Conn, win: Window, dur_ms: u64, interval_ms: u64) {
        if dur_ms == 0 {
            return;
        }
        if self.tick_atom == 0 {
            self.tick_atom = conn.intern_atom(false, b"_MARKHOR_MENU_TICK")
                .ok().and_then(|c| c.reply().ok()).map(|r| r.atom).unwrap_or(0);
        }
        let atom = self.tick_atom;
        if atom == 0 {
            return;
        }
        std::thread::spawn(move || {
            let Ok((tconn, _)) = markhor_x11::connect() else { return };
            let frames = (dur_ms / interval_ms.max(1)).max(1) + 1;
            for _ in 0..frames {
                std::thread::sleep(std::time::Duration::from_millis(interval_ms.max(1)));
                let ev = ClientMessageEvent {
                    response_type: CLIENT_MESSAGE_EVENT,
                    format: 32,
                    sequence: 0,
                    window: win,
                    type_: atom,
                    data: ClientMessageData::from([0u32; 5]),
                };
                if tconn.send_event(false, win, EventMask::NO_EVENT, ev).is_err() {
                    break;
                }
                let _ = tconn.flush();
            }
        });
    }

    /// Exact card size `open` will use for `items` on this
    /// screen (same live-theme poll, text measurement and
    /// screen cap), so a host can anchor the menu by its real
    /// bottom or centre instead of guessing a height — the
    /// Dock's fixed `click_y - 190` guess floated a 62 px menu
    /// 93 px above the bar (owner QEMU test 2026-12-19).
    pub fn card_size(&mut self, conn: &Conn, items: &[MenuItem]) -> (i32, i32) {
        self.theme.poll();
        let m = self.theme.metrics.clone();
        let (w, content_h) = self.cached_menu_size(items, &m);
        let (sw, sh) = markhor_x11::screen_size(conn, self.screen);
        // R12: width capped to the screen like height already
        // was — a long window title / file name / menu_min_width
        // token (sanitises to 2048) made a card wider than the
        // screen, clamped to x=spacing_xs with its right side
        // (chevrons, checkmarks) off-screen. Labels truncate
        // in their text box at the capped width.
        let w = w.min((sw as i32 - 2 * m.spacing_xs).max(1));
        let view = menu_view(content_h, sh as i32 - 2 * m.spacing_xs, m.menu_padding_y);
        (w, view.card_h)
    }

    /// Open the root menu with its card's top-left at (x, y) in
    /// root coordinates (clamped to the screen).
    pub fn open(&mut self, conn: &Conn, x: i32, y: i32, items: Vec<MenuItem>) {
        // v0.0.16: the menu owns a LiveTheme that nothing ever
        // polled, so menus in long-lived hosts (markhor-wm's desktop
        // menu, the Dock menu) kept the startup appearance
        // forever — white cards in dark mode. Poll on open: a
        // menu is short-lived, so open-time is the right grain.
        self.theme.poll();
        self.refresh_keymap(conn);
        self.close_all(conn);
        // Item P8: opening a context menu closes every other
        // shell popup (panel menu, Control Hub, …) via the
        // shared root epoch.
        if let Some(atoms) = self.atoms(conn) {
            let _ = markhor_x11::bump_popup_epoch(conn, self.root, &atoms);
        }
        let m = self.theme.metrics.clone();
        let (w, content_h) = self.cached_menu_size(&items, &m);
        let (sw, sh) = markhor_x11::screen_size(conn, self.screen);
        let w = w.min((sw as i32 - 2 * m.spacing_xs).max(1)); // R12 width cap, see card_size
        // v0.0.173: cap the card to the screen (spacing_xs
        // margin, the old literal 4) and scroll the overflow.
        let view = menu_view(content_h, sh as i32 - 2 * m.spacing_xs, m.menu_padding_y);
        let cx = x.clamp(m.spacing_xs, (sw as i32 - w - m.spacing_xs).max(m.spacing_xs));
        let cy = y.clamp(m.spacing_xs, (sh as i32 - view.card_h - m.spacing_xs).max(m.spacing_xs));
        self.push_level(conn, cx, cy, w, content_h, view, items, -1);
    }

    fn push_level(&mut self, conn: &Conn, card_x: i32, card_y: i32, card_w: i32, content_h: i32, view: MenuView, items: Vec<MenuItem>, parent_item: i32) {
        // Live theme reload at the same grain as open(): a submenu
        // opened after a theme change (incl. Reduce Motion) uses
        // the current tokens for its entrance duration.
        self.theme.poll();
        let m = self.theme.metrics.clone();
        let card_h = view.card_h;
        let mg = markhor_render::popup_margin_live(&m, markhor_x11::comp_off(conn, self.root));
        // v0.0.151: opaque surface background pixel so the
        // map-before-first-present frame is the card colour,
        // never transparent-black (comp-off menu flash).
        let win = match markhor_x11::create_argb_window_bg(
            conn,
            self.screen,
            self.root,
            (card_x - mg) as i16,
            (card_y - mg) as i16,
            (card_w + 2 * mg) as u16,
            (card_h + 2 * mg) as u16,
            self.visual,
            self.colormap,
            EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION | EventMask::EXPOSURE | EventMask::KEY_PRESS,
            true,
            // Comp-off only (mg == 0, shaped card): comp-on the
            // margin must stay transparent for the shadow.
            if mg == 0 { 0xff00_0000 | self.theme.theme.colors.surface_pixel() } else { 0 },
        ) {
            Ok(w) => w,
            Err(_) => return,
        };
        // v0.0.53: comp-off (mg == 0) shape the window to the
        // card so corners show what is beneath, never a painted
        // wallpaper backdrop (stale-strip defect).
        if mg == 0 {
            markhor_render::shape_window_rounded(conn, win, 0, 0, card_w, card_h, m.menu_radius);
        }
        // S12-001: ABOVE so the Dock restack slots below
        // this menu instead of covering its bottom items;
        // POPUP_MENU type for every other shell/WM reader.
        if self.popup_type_atom == 0 {
            self.popup_type_atom = conn.intern_atom(false, b"_NET_WM_WINDOW_TYPE_POPUP_MENU")
                .ok().and_then(|c| c.reply().ok()).map(|r| r.atom).unwrap_or(0);
        }
        if let Some(atoms) = self.atoms(conn) {
            crate::mark_above_with_atoms(conn, win, &atoms);
            if self.popup_type_atom != 0 {
                let _ = conn.change_property32(PropMode::REPLACE, win,
                    atoms.net_wm_window_type, AtomEnum::ATOM,
                    &[self.popup_type_atom]);
            }
        } else {
            crate::mark_above(conn, win);
        }
        let _ = conn.map_window(win);
        let _ = conn.configure_window(win,
            &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
        if self.stack.is_empty() {
            self.prev_focus = conn.get_input_focus().ok()
                .and_then(|c| c.reply().ok()).map(|r| r.focus)
                .filter(|f| *f != 0 && *f != self.root);
            self.type_buf.0.clear();
        }
        let _ = conn.set_input_focus(InputFocus::PARENT, win, Time::CURRENT_TIME);
        // Item P8: the first level takes the pointer grab.
        if self.stack.is_empty() {
            self.grabbed = markhor_x11::grab_popup_pointer(conn, win);
        }
        // Keyboard focus starts on the first actionable row
        // (macOS highlights the first item), so Down/Return work
        // predictably from the moment the menu opens.
        let hover = items.iter().position(|i| !i.is_sep() && i.enabled).map(|i| i as i32).unwrap_or(-1);
        let reduced = m.reduced_performance(markhor_x11::comp_off(conn, self.root));
        let entrance = Entrance::new_perf(&m, MotionKind::Menu, reduced);
        println!("ENTRANCE kind=menu dur_ms={}", entrance.duration_ms());
        println!("MENU_GEOM level={} card_x={} card_y={} card_w={} card_h={} content_h={} view_h={} max_scroll={}", self.stack.len(), card_x, card_y, card_w, card_h, content_h, view.view_h, view.max_scroll);
        let dur_ms = entrance.duration_ms();
        self.stack.push(OpenMenu { win, items, card_x, card_y, card_w, card_h, view_h: view.view_h, max_scroll: view.max_scroll, scroll: 0, hover, parent_item, mg, entrance, scene: markhor_render::scene::Scene::new(), prev_alpha: 0.0, sb_drag: None, last_scroll: std::time::Instant::now() });
        self.draw_top(conn);
        let _ = conn.flush();
        // Batch B entrance: NEVER sleep on the UI thread (the
        // old loop froze input for the whole ~160 ms entrance
        // on every open — "menus slow/glitch"). Geometry is
        // final from the first frame; a ticker thread posts
        // tick ClientMessages at the frame interval and
        // handle_event redraws each frame, ending with the
        // settled frame. Input is handled immediately, at
        // final geometry, throughout.
        self.spawn_entrance_ticks(conn, win, dur_ms, m.frame_interval_ms(reduced));
    }

    fn open_submenu(&mut self, conn: &Conn, parent_idx: usize) {
        // Close any levels above the parent first.
        while self.stack.len() > parent_idx + 1 {
            if let Some(l) = self.stack.pop() {
                let _ = conn.destroy_window(l.win);
            }
        }
        let parent = &self.stack[parent_idx];
        let item_idx = parent.hover;
        if item_idx < 0 {
            return;
        }
        let item = &parent.items[item_idx as usize];
        if item.submenu.is_empty() || !item.enabled {
            return;
        }
        let sub_items = item.submenu.clone();
        let (px, py, pw) = (parent.card_x, parent.card_y, parent.card_w);
        // Y of the parent item's visible top (root coords):
        // content top shifted by the parent's scroll offset.
        let m = self.theme.metrics.clone();
        let iy = py + m.menu_padding_y + item_top(parent, &m, item_idx) - parent.scroll;
        let (w, content_h) = self.cached_menu_size(&sub_items, &m);
        let (sw, sh) = markhor_x11::screen_size(conn, self.screen);
        let w = w.min((sw as i32 - 2 * m.spacing_xs).max(1)); // R12 width cap
        let view = menu_view(content_h, sh as i32 - 2 * m.spacing_xs, m.menu_padding_y);
        let mut cx = px + pw - m.spacing_xs;
        if cx + w > sw as i32 - m.spacing_xs {
            cx = (px - w + m.spacing_xs).max(m.spacing_xs);
        }
        let cy = iy.clamp(m.spacing_xs, (sh as i32 - view.card_h - m.spacing_xs).max(m.spacing_xs));
        self.push_level(conn, cx, cy, w, content_h, view, sub_items, item_idx);
    }

    fn close_all(&mut self, conn: &Conn) {
        if self.grabbed {
            self.grabbed = false;
            markhor_x11::ungrab_popup_pointer(conn);
        }
        let was_open = !self.stack.is_empty();
        for l in self.stack.drain(..) {
            let _ = conn.destroy_window(l.win);
        }
        // R5: hand the keyboard back to whoever had it
        // before the menu stole it (see prev_focus). A
        // since-destroyed target just errors async.
        if was_open {
            if let Some(f) = self.prev_focus.take() {
                let _ = conn.set_input_focus(InputFocus::PARENT, f, Time::CURRENT_TIME);
            }
        }
        let _ = conn.flush();
    }

    /// Retained-mode level (v0.0.40): backdrop/shadow node +
    /// card node + one node per item, mirroring the panel
    /// dropdowns (v0.0.39). Entrance frames present via
    /// changed-block diff; settled hover repaints and presents
    /// only the two affected item rows. Named deltas vs the old
    /// group paint (same as Control Hub v0.0.38 / panel
    /// v0.0.39): shadow full-strength from the first entrance
    /// frame, settle offset rounded to whole pixels, item text
    /// grayscale AA on its transparent retained raster.
    fn draw_level(&mut self, conn: &Conn, li: usize) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (win, mg, w, h, card_x, card_y, hover, items, alpha, dy, scroll, view_h, max_scroll) = {
            let level = &self.stack[li];
            // v0.0.19 entrance: content fades + rises into place
            // inside the final-geometry window. Comp-off
            // (mg == 0) is alpha-only so the card never slides
            // off its painted backdrop. Reduce Motion is read
            // live: it forces the settled frame even mid-entrance.
            // v0.0.53: comp-off (mg == 0) there is nothing to
            // fade against — a translucent card over a bare
            // server renders dark/black, the stale-partial look.
            // Instant, opaque card; shape carries the corners.
            // v0.1.4 stage 2: comp-off slide the opaque
            // shaped window down into place (was instant).
            // R174: Reduce Motion cross-fades comp-on
            // (offset zero via effective_intensity);
            // comp-off stays instant opaque (no slide,
            // no translucent-over-bare-server).
            let (alpha, dy) = if !m.fade_on()
                || (level.mg == 0 && !m.animations_on()) {
                (1.0, 0.0)
            } else {
                level.entrance.note_frame();
                if level.mg == 0 {
                    crate::slide_window(conn, level.win, level.card_x,
                        level.card_y - level.entrance.offset(&m).round() as i32);
                    (1.0, 0.0)
                } else {
                    (level.entrance.alpha(), -level.entrance.offset(&m))
                }
            };
            (level.win, level.mg, level.card_w, level.card_h, level.card_x, level.card_y, level.hover, level.items.clone(), alpha, dy, level.scroll, level.view_h, level.max_scroll)
        };
        let dy_i = dy.round() as i32;
        let common = {
            let mut v = VersionBuilder::new();
            v.u64(self.theme.generation)
                .str(&t.mode)
                .i32(mg).i32(w).i32(h)
                .i32(card_x).i32(card_y).i32(scroll).i32(max_scroll);
            v.finish()
        };
        let mut specs: Vec<NodeSpec> = vec![
            NodeSpec::new(1, Bounds::new(0, 0, w + 2 * mg, h + 2 * mg), common),
            NodeSpec::new(2, Bounds::new(mg, mg + dy_i, w, h), common).with_opacity(alpha),
        ];
        // Rows are laid out in content coords, shifted by the
        // scroll offset, and clipped to the viewport inside
        // the padding (v0.0.173): a partially scrolled row
        // paints only its visible slice, never over the card
        // edge or the shadow margin. Short menus (scroll 0,
        // view == content) get exactly the old bounds.
        let mut item_y: Vec<i32> = Vec::new();
        let mut item_clip: Vec<i32> = Vec::new();
        let mut y = m.menu_padding_y - scroll;
        for (i, item) in items.iter().enumerate() {
            let ih = item.row_h(&m);
            item_y.push(y);
            let clip_top = y.max(m.menu_padding_y);
            let clip_bot = (y + ih).min(m.menu_padding_y + view_h);
            item_clip.push(clip_top);
            if clip_bot > clip_top {
                let version = {
                    let mut v = VersionBuilder::new();
                    v.u64(self.theme.generation)
                        .str(&t.mode)
                        .str(&item.label)
                        .bool(item.enabled)
                        .bool(item.checked)
                        .bool(!item.submenu.is_empty())
                        .bool(hover == i as i32)
                        .i32(scroll);
                    v.finish()
                };
                specs.push(
                    NodeSpec::new(100 + i as u64, Bounds::new(mg, mg + dy_i + clip_top, w, clip_bot - clip_top), version)
                        .with_opacity(alpha),
                );
            }
            y += ih;
        }
        // Scroll affordance (v0.0.173): the shared scrollbar
        // thumb, 6 px at the card's right edge like the
        // Contacts gutters, only when the menu overflows.
        let (thumb_y, thumb_h) = if max_scroll > 0 {
            crate::scrollbar_thumb(m.menu_padding_y, view_h, view_h, max_scroll, scroll)
        } else {
            (m.menu_padding_y, 0)
        };
        // v0.0.224: paint gated on scrollbar_visibility
        // (press gates identically).
        let sb_shown = crate::scrollbar_shown(
            &m.scrollbar_visibility,
            self.stack[li].sb_drag.is_some(),
            self.stack[li].last_scroll.elapsed().as_millis());
        if thumb_h > 0 && sb_shown {
            let version = {
                let mut v = VersionBuilder::new();
                v.u64(common).bool(sb_shown).i32(scroll);
                v.finish()
            };
            specs.push(
                NodeSpec::new(3, Bounds::new(mg + w - 10, mg + dy_i + thumb_y, 6, thumb_h), version)
                    .with_opacity(alpha),
            );
        }
        let (_screen, _root) = (self.screen, self.root);
        let painter = &mut |id, ctx: &cairo::Context, _nw, _nh| {
            match id {
                1 => {
                    // v0.0.53: shadow only comp-on; comp-off the
                    // window is shaped to the card, no backdrop.
                    if mg > 0 {
                        ctx.translate(mg as f64, mg as f64);
                        markhor_render::draw_shadow(ctx, &m, 0.0, 0.0, w as f64, h as f64, m.menu_radius);
                    }
                }
                3 => {
                    markhor_render::fill_rounded(ctx, 0.0, 0.0, crate::SCROLLBAR_THUMB_W, thumb_h as f64, crate::SCROLLBAR_THUMB_W / 2.0, t.colors.c(&t.colors.text_secondary).with_alpha(crate::SCROLLBAR_THUMB_ALPHA));
                }
                2 => {
                    crate::draw_popup_card(ctx, 0.0, 0.0, w as f64, h as f64,
                        m.menu_radius, m.popup_card_alpha(mg == 0), &t);
                }
                _ => {
                    let i = (id - 100) as usize;
                    let Some(item) = items.get(i) else { return };
                    // Node-local: (0,0) is the row's CLIPPED
                    // top in card coordinates; painters below
                    // work in card coordinates, so shift by it
                    // (== row top when unscrolled/unclipped).
                    let iy = item_y[i] as f64;
                    ctx.translate(0.0, -(item_clip[i] as f64));
                    let mut fo = cairo::FontOptions::new().unwrap();
                    fo.set_antialias(cairo::Antialias::Gray);
                    ctx.set_font_options(&fo);
                    // v0.0.31: shared row layout — bubble inset
                    // from the card, check column + label inset
                    // from the bubble by selection_padding_x, ink
                    // centred in the bubble.
                    let row = menu_row_layout(&m, w as f64, iy, m.menu_item_height as f64, true);
                    if item.is_sep() {
                        // v0.0.227: separator inset is the
                        // menu family token (menu_padding_x
                        // 14, same as panel dropdowns; was
                        // row.icon_x 12), line centred in
                        // menu_separator_height.
                        crate::draw_hairline_h(ctx, m.menu_padding_x as f64,
                            iy + (m.menu_separator_height / 2) as f64,
                            w as f64 - 2.0 * m.menu_padding_x as f64, &t);
                        return;
                    }
                    let hot = hover == i as i32 && item.enabled;
                    // 2026-12-21: filled pair, not raw accent +
                    // readable_on (that put black ink on the
                    // dark-mode blue).
                    let (hot_fill, hot_ink) = t.colors.accent_pair();
                    if hot {
                        markhor_render::draw_selection_bubble(ctx, row.bubble_x, row.bubble_y, row.bubble_w, row.bubble_h, m.selection_radius, hot_fill);
                    }
                    let col = if !item.enabled {
                        // R112: token, not a literal — disabled
                        // distinctness is user-tunable.
                        t.colors.c(&t.colors.text).with_alpha(m.disabled_alpha)
                    } else if hot {
                        hot_ink
                    } else {
                        t.colors.c(&t.colors.text)
                    };
                    if item.checked {
                        let check_fg = if !item.enabled { col }
                            else if hot { hot_ink }
                            else { t.colors.c(&t.colors.text) };
                        markhor_render::draw_text_vcenter(ctx, row.icon_x, row.bubble_y, row.bubble_h, &m.font_family, m.menu_font_size, markhor_render::Weight::Semibold, check_fg, "\u{2713}");
                    }
                    let chevron_room = if item.submenu.is_empty() { 0.0 } else { m.spacing_md as f64 + check_col(&m) };
                    markhor_render::draw_text_box_vcenter(ctx, row.text_x, row.bubble_y, (row.text_max_w - chevron_room).max(0.0), row.bubble_h, &m.font_family, m.menu_font_size, markhor_render::Weight::Normal, col, &item.label, false);
                    if !item.submenu.is_empty() {
                        let (cw2, _) = markhor_render::text_size(ctx, &m.font_family, m.menu_font_size, markhor_render::Weight::Normal, "\u{203a}");
                        let cx2 = row.bubble_x + row.bubble_w - markhor_render::text_inset_x(&m) - cw2;
                        markhor_render::draw_text_vcenter(ctx, cx2, row.bubble_y, row.bubble_h, &m.font_family, m.menu_font_size, markhor_render::Weight::Normal, col, "\u{203a}");
                    }
                }
            }
        };
        let level = &mut self.stack[li];
        if alpha < 0.999 || level.prev_alpha < 0.999 {
            level.scene.frame_present_changed(conn, win, w + 2 * mg, h + 2 * mg, &specs, painter, m.repaint_block_px);
        } else {
            level.scene.frame(conn, win, w + 2 * mg, h + 2 * mg, &specs, painter);
        }
        level.prev_alpha = alpha;
    }

    fn draw_top(&mut self, conn: &Conn) {
        if !self.stack.is_empty() {
            let li = self.stack.len() - 1;
            self.draw_level(conn, li);
        }
    }

    /// Routing while the pointer grab is active (item P8):
    /// X delivers every press/motion to the GRAB window
    /// (level 0) with coordinates relative to it, so routing
    /// by `e.event` sends submenu clicks to the parent level
    /// (found live: a click on a submenu row re-triggered the
    /// parent item and never dispatched). Route by ROOT
    /// coordinates: the deepest level whose window rect
    /// contains the point owns it. Returns (level, y relative
    /// to that level's window top).
    fn route_root(&self, rx: i32, ry: i32) -> Option<(usize, i32)> {
        for (i, l) in self.stack.iter().enumerate().rev() {
            let (wx, wy) = (l.card_x - l.mg, l.card_y - l.mg);
            let (ww, wh) = (l.card_w + l.mg * 2, l.card_h + l.mg * 2);
            if rx >= wx && rx < wx + ww && ry >= wy && ry < wy + wh {
                return Some((i, ry - wy));
            }
        }
        None
    }

    /// Scroll one level by `delta` px (clamped); closes any
    /// deeper level and re-hovers the row under `win_y` when
    /// given. Returns true when the offset actually changed.
    fn scroll_level(&mut self, conn: &Conn, li: usize, delta: i32, win_y: Option<i32>) -> bool {
        let m = self.theme.metrics.clone();
        let old = self.stack[li].scroll;
        let new = (old + delta).clamp(0, self.stack[li].max_scroll);
        if new == old {
            return false;
        }
        self.stack[li].scroll = new;
        self.stack[li].last_scroll = std::time::Instant::now();
        while self.stack.len() > li + 1 {
            if let Some(l) = self.stack.pop() {
                let _ = conn.destroy_window(l.win);
            }
        }
        if let Some(wy) = win_y {
            self.stack[li].hover = item_at(&self.stack[li], &m, wy);
        }
        println!("MENU_SCROLL level={} scroll={} max_scroll={} hover={}", li, new, self.stack[li].max_scroll, self.stack[li].hover);
        self.draw_level(conn, li);
        let _ = conn.flush();
        true
    }

    /// Reveal the hovered row of the top level after a
    /// keyboard move (v0.0.173).
    fn reveal_hover(&mut self, conn: &Conn, li: usize) {
        let m = self.theme.metrics.clone();
        let idx = self.stack[li].hover;
        if idx < 0 {
            return;
        }
        let top = item_top(&self.stack[li], &m, idx);
        let ih = self.stack[li].items[idx as usize].row_h(&m);
        let target = menu_reveal(self.stack[li].scroll, self.stack[li].view_h, top, ih, self.stack[li].max_scroll);
        let delta = target - self.stack[li].scroll;
        if delta != 0 {
            self.scroll_level(conn, li, delta, None);
        } else {
            self.draw_level(conn, li);
            let _ = conn.flush();
        }
    }

    /// Route an event. Call for EVERY event while a menu is
    /// open, before the host's own handling.
    pub fn handle_event(&mut self, conn: &Conn, event: &Event) -> Outcome {
        if self.stack.is_empty() {
            return Outcome::Ignored;
        }
        let m = self.theme.metrics.clone();
        match event {
            Event::ClientMessage(e) if self.tick_atom != 0 && e.type_ == self.tick_atom => {
                // Entrance tick (Batch B): redraw at the
                // current progress; the final tick lands the
                // settled frame. Consumed either way.
                if self.stack.iter().any(|l| l.win == e.window) {
                    self.draw_top(conn);
                    let _ = conn.flush();
                }
                Outcome::Consumed
            }
            Event::Expose(e) => {
                if e.count > 0 { return Outcome::Consumed; } // coalesce shape-expose burst (v0.0.53)
                for li in 0..self.stack.len() {
                    if self.stack[li].win == e.window {
                        // Pixels lost: re-present the composite.
                        self.stack[li].scene.invalidate_present();
                        self.draw_level(conn, li);
                        return Outcome::Consumed;
                    }
                }
                Outcome::Ignored
            }
            Event::MotionNotify(e) => {
                // v0.0.224: thumb drag owns motion (no
                // hover/submenu churn under it).
                if let Some(li) = self.stack.iter().position(|l| l.sb_drag.is_some()) {
                    let (grab, track_y, track_h, thumb_h, max_scroll) =
                        self.stack[li].sb_drag.unwrap();
                    let win_y = if self.grabbed {
                        e.root_y as i32 - (self.stack[li].card_y - self.stack[li].mg)
                    } else {
                        e.event_y as i32
                    };
                    let next = crate::scrollbar_drag_scroll(
                        win_y, grab, track_y, track_h, thumb_h, max_scroll);
                    let delta = next - self.stack[li].scroll;
                    if delta != 0 {
                        self.scroll_level(conn, li, delta, None);
                        println!("MENU_SB_DRAG level={} scroll={} max_scroll={}",
                            li, self.stack[li].scroll, max_scroll);
                    }
                    return Outcome::Consumed;
                }
                let (li, win_y) = if self.grabbed {
                    match self.route_root(e.root_x as i32, e.root_y as i32) {
                        Some(v) => v,
                        None => return Outcome::Consumed,
                    }
                } else {
                    match self.stack.iter().position(|l| l.win == e.event) {
                        Some(i) => (i, e.event_y as i32),
                        None => return Outcome::Ignored,
                    }
                };
                let idx = item_at(&self.stack[li], &m, win_y);
                if idx != self.stack[li].hover {
                    self.stack[li].hover = idx;
                    // Hovering a different parent item closes
                    // any deeper level (reopened on dwell/click).
                    while self.stack.len() > li + 1 {
                        if let Some(l) = self.stack.pop() {
                            let _ = conn.destroy_window(l.win);
                        }
                    }
                    self.draw_level(conn, li);
                    // Open submenus on hover without a click
                    // (macOS behaviour; our menus are small, so
                    // no dwell timer is needed).
                    if idx >= 0 && !self.stack[li].items[idx as usize].submenu.is_empty() && self.stack[li].items[idx as usize].enabled {
                        self.open_submenu(conn, li);
                    }
                }
                Outcome::Consumed
            }
            Event::ButtonPress(e) => {
                if e.detail == 4 || e.detail == 5 {
                    // v0.0.173: wheel scrolls the level under
                    // the pointer (was swallowed when menus
                    // could not overflow).
                    let routed = if self.grabbed {
                        self.route_root(e.root_x as i32, e.root_y as i32)
                    } else {
                        self.stack.iter().position(|l| l.win == e.event).map(|i| (i, e.event_y as i32))
                    };
                    if let Some((li, win_y)) = routed {
                        let delta = menu_wheel_delta(e.detail, m.menu_item_height, m.scroll_factor());
                        self.scroll_level(conn, li, delta, Some(win_y));
                    }
                    return Outcome::Consumed;
                }
                // Item P8: while grabbed, presses arrive here from
                // anywhere — route by root coordinates (see
                // route_root); a press outside every level's
                // window rect dismisses (the grab consumes it).
                let (li, win_y) = if self.grabbed {
                    match self.route_root(e.root_x as i32, e.root_y as i32) {
                        Some(v) => v,
                        None => {
                            self.close_all(conn);
                            return Outcome::Closed;
                        }
                    }
                } else {
                    match self.stack.iter().position(|l| l.win == e.event) {
                        Some(i) => (i, e.event_y as i32),
                        None => {
                            // Click anywhere else dismisses.
                            self.close_all(conn);
                            return Outcome::Closed;
                        }
                    }
                };
                // v0.0.224: scrollbar gutter before row
                // hits — thumb drags, track pages/jumps
                // per scrollbar_click, never activates
                // or dismisses. Only while shown.
                if e.detail == 1 && self.stack[li].max_scroll > 0
                    && crate::scrollbar_shown(
                        &m.scrollbar_visibility,
                        self.stack[li].sb_drag.is_some(),
                        self.stack[li].last_scroll.elapsed().as_millis())
                {
                    let lvl = &self.stack[li];
                    let win_x = if self.grabbed {
                        e.root_x as i32 - (lvl.card_x - lvl.mg)
                    } else {
                        e.event_x as i32
                    };
                    let track_x = lvl.mg + lvl.card_w - 10;
                    let track_y = lvl.mg + m.menu_padding_y;
                    let track_h = lvl.view_h;
                    let (thumb_y, thumb_h) = crate::scrollbar_thumb(
                        m.menu_padding_y, lvl.view_h, lvl.view_h,
                        lvl.max_scroll, lvl.scroll);
                    let thumb_y = lvl.mg + thumb_y;
                    if win_x >= track_x - m.spacing_xs
                        && win_x < track_x + 6 + m.spacing_xs
                        && win_y >= track_y && win_y < track_y + track_h {
                        self.stack[li].last_scroll = std::time::Instant::now();
                        if win_y >= thumb_y && win_y < thumb_y + thumb_h {
                            self.stack[li].sb_drag = Some((
                                win_y - thumb_y, track_y, track_h,
                                thumb_h, self.stack[li].max_scroll));
                            println!("MENU_SB_DRAG_BEGIN level={} scroll={} max_scroll={} grab={} thumb_y={} thumb_h={} track_x={} track_y={} track_h={}",
                                li, self.stack[li].scroll, self.stack[li].max_scroll,
                                win_y - thumb_y, thumb_y, thumb_h,
                                track_x, track_y, track_h);
                        } else {
                            let cur = self.stack[li].scroll;
                            let max_scroll = self.stack[li].max_scroll;
                            let next = crate::scrollbar_click_scroll(
                                win_y, track_y, track_h, cur, max_scroll,
                                track_h, m.scrollbar_click == "position");
                            self.scroll_level(conn, li, next - cur, None);
                            println!("MENU_SB_TRACK level={} scroll={} max_scroll={}",
                                li, self.stack[li].scroll, max_scroll);
                        }
                        return Outcome::Consumed;
                    }
                }
                let idx = item_at(&self.stack[li], &m, win_y);
                if idx < 0 {
                    // Click in the margin / on a separator: inside
                    // the top window it is ignored; on a parent
                    // level it dismisses the deeper level only.
                    if li + 1 == self.stack.len() {
                        return Outcome::Consumed;
                    }
                    while self.stack.len() > li + 1 {
                        if let Some(l) = self.stack.pop() {
                            let _ = conn.destroy_window(l.win);
                        }
                    }
                    return Outcome::Consumed;
                }
                let item = self.stack[li].items[idx as usize].clone();
                if !item.enabled {
                    return Outcome::Consumed;
                }
                if !item.submenu.is_empty() {
                    self.stack[li].hover = idx;
                    self.draw_level(conn, li);
                    self.open_submenu(conn, li);
                    return Outcome::Consumed;
                }
                let action = item.action.clone();
                self.close_all(conn);
                Outcome::Action(action)
            }
            Event::ButtonRelease(e) => {
                if e.detail == 1 {
                    if let Some(li) = self.stack.iter().position(|l| l.sb_drag.is_some()) {
                        let (_, _, _, _, max_scroll) =
                            self.stack[li].sb_drag.take().unwrap();
                        self.stack[li].last_scroll = std::time::Instant::now();
                        println!("MENU_SB_DRAG_END level={} scroll={} max_scroll={}",
                            li, self.stack[li].scroll, max_scroll);
                        self.draw_level(conn, li);
                        let _ = conn.flush();
                        return Outcome::Consumed;
                    }
                }
                Outcome::Ignored
            }
            Event::KeyPress(e) => {
                let top_win = self.stack.last().map(|l| l.win).unwrap_or(0);
                if e.event != top_win && !self.stack.iter().any(|l| l.win == e.event) {
                    return Outcome::Ignored;
                }
                let li = self.stack.len() - 1;
                // v0.0.224: keysym decode (RDP layouts).
                let key = match &self.keymap {
                    Some(km) => km.decode(e.detail, u16::from(e.state)),
                    None => crate::decode_key(e.detail, u16::from(e.state)),
                };
                match key {
                    Some(crate::Key::Escape) => {
                        // Escape: close one level, or all.
                        if self.stack.len() > 1 {
                            if let Some(l) = self.stack.pop() {
                                let _ = conn.destroy_window(l.win);
                            }
                            let _ = conn.flush();
                            Outcome::Consumed
                        } else {
                            self.close_all(conn);
                            Outcome::Closed
                        }
                    }
                    Some(crate::Key::Up | crate::Key::Down | crate::Key::PageUp | crate::Key::PageDown | crate::Key::Home | crate::Key::End) => {
                        // Up/Down step (wrapping), PageUp/
                        // PageDown jump a viewport of rows,
                        // Home/End jump to the ends (v0.0.173);
                        // the selection is revealed by
                        // scrolling when it leaves the viewport.
                        let actionable: Vec<bool> = self.stack[li].items.iter().map(|i| !i.is_sep() && i.enabled).collect();
                        let page = (self.stack[li].view_h / m.menu_item_height.max(1)).max(1);
                        let cur = self.stack[li].hover;
                        let delta = match key {
                            Some(crate::Key::Down) => 1,
                            Some(crate::Key::Up) => -1,
                            Some(crate::Key::PageDown) => page.max(2),
                            Some(crate::Key::PageUp) => -page.max(2),
                            Some(crate::Key::End) => actionable.len() as i32,
                            _ => -(actionable.len() as i32),
                        };
                        let next = menu_step(&actionable, cur, delta);
                        if next >= 0 {
                            self.stack[li].hover = next;
                            self.reveal_hover(conn, li);
                            println!("MENU_KEY level={} hover={} scroll={}", li, next, self.stack[li].scroll);
                        }
                        Outcome::Consumed
                    }
                    Some(crate::Key::Right) => {
                        // Right: open the submenu of the selection.
                        let idx = self.stack[li].hover;
                        if idx >= 0 && !self.stack[li].items[idx as usize].submenu.is_empty() {
                            self.open_submenu(conn, li);
                        }
                        Outcome::Consumed
                    }
                    Some(crate::Key::Left) => {
                        // Left: close the deepest level.
                        if self.stack.len() > 1 {
                            if let Some(l) = self.stack.pop() {
                                let _ = conn.destroy_window(l.win);
                            }
                            let _ = conn.flush();
                        }
                        Outcome::Consumed
                    }
                    Some(crate::Key::Enter) | Some(crate::Key::Char(' ')) => {
                        // Return / space: activate the selection.
                        let idx = self.stack[li].hover;
                        if idx < 0 {
                            return Outcome::Consumed;
                        }
                        let item = self.stack[li].items[idx as usize].clone();
                        if !item.enabled {
                            return Outcome::Consumed;
                        }
                        if !item.submenu.is_empty() {
                            self.open_submenu(conn, li);
                            return Outcome::Consumed;
                        }
                        let action = item.action.clone();
                        self.close_all(conn);
                        Outcome::Action(action)
                    }
                    Some(crate::Key::Char(c)) if c.is_alphanumeric() => {
                        // R5 type-ahead, same 800 ms rule as
                        // the panel menus: a fresh letter
                        // cycles from after the selection,
                        // a run accumulates ("lo" -> Log Out).
                        if self.type_buf.1.elapsed() > std::time::Duration::from_millis(800) {
                            self.type_buf.0.clear();
                        }
                        self.type_buf.0.push(c);
                        self.type_buf.1 = std::time::Instant::now();
                        let rows: Vec<(&str, bool)> = self.stack[li].items.iter()
                            .map(|i| (i.label.as_str(), i.enabled)).collect();
                        let from = if self.type_buf.0.chars().count() == 1 {
                            self.stack[li].hover + 1
                        } else { 0 };
                        let idx = menu_type_ahead(&rows, &self.type_buf.0.clone(), from);
                        if idx >= 0 {
                            self.stack[li].hover = idx;
                            self.reveal_hover(conn, li);
                            println!("MENU_KEY typeahead={:?} hover={}", self.type_buf.0, idx);
                        }
                        Outcome::Consumed
                    }
                    _ => Outcome::Consumed,
                }
            }
            _ => Outcome::Ignored,
        }
    }

    /// Programmatic close (host is quitting / navigating).
    pub fn close(&mut self, conn: &Conn) {
        self.close_all(conn);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r257_checked_label_suffix() {
        assert_eq!(checked_label("as Icons", true), "as Icons \u{2713}");
        assert_eq!(checked_label("as List", false), "as List");
    }

    #[test]
    fn menu_type_ahead_wraps_and_skips() {
        let rows = [("About", true), ("-", true), ("Lock Screen", true),
                    ("Log Out", true), ("Log Disabled", false)];
        assert_eq!(menu_type_ahead(&rows, "lo", 0), 2);
        assert_eq!(menu_type_ahead(&rows, "log ", 0), 3);
        assert_eq!(menu_type_ahead(&rows, "l", 3), 3);
        assert_eq!(menu_type_ahead(&rows, "a", 2), 0); // wraps
        assert_eq!(menu_type_ahead(&rows, "out", 0), 3);
        assert_eq!(menu_type_ahead(&rows, "scr", 0), 2);
        assert_eq!(menu_type_ahead(&rows, "z", 0), -1);
        assert_eq!(menu_type_ahead(&rows, "", 0), -1);
    }

    #[test]
    fn menu_view_caps_tall_menus_and_keeps_short_ones() {
        // 40 groups: Groups submenu content 40*26 = 1040,
        // Contacts Group menu 44*26+9 = 1153 (pad 5). On a
        // 720 screen with spacing_xs margins the card caps
        // at 712 and the overflow scrolls.
        let sub = menu_view(1040, 720 - 8, 5);
        assert_eq!((sub.card_h, sub.view_h, sub.max_scroll), (712, 702, 338));
        let group = menu_view(1153, 720 - 8, 5);
        assert_eq!((group.card_h, group.max_scroll), (712, 451));
        // Panel dropdown under the bar: avail 720-32-4 = 684.
        let panel = menu_view(1153, 684, 5);
        assert_eq!((panel.card_h, panel.view_h, panel.max_scroll), (684, 674, 479));
        // Short menu: exact old height, no scroll.
        let short = menu_view(4 * 26 + 9, 712, 5);
        assert_eq!((short.card_h, short.view_h, short.max_scroll), (123, 113, 0));
        // Degenerate avail never makes a negative viewport.
        assert_eq!(menu_view(1040, 0, 5).view_h, 1);
    }

    #[test]
    fn menu_hit_test_and_reveal_under_scroll() {
        // 40 rows of 26, pad 5, viewport 702 (27 rows).
        let heights = vec![26; 40];
        let sep = vec![false; 40];
        assert_eq!(menu_item_at(&heights, &sep, 5, 702, 0, 5), 0);
        assert_eq!(menu_item_at(&heights, &sep, 5, 702, 0, 4), -1);
        assert_eq!(menu_item_at(&heights, &sep, 5, 702, 0, 5 + 702), -1);
        // Scrolled to the end (max 338): last row at the
        // viewport bottom, first visible row is 13.
        assert_eq!(menu_item_at(&heights, &sep, 5, 702, 338, 5), 13);
        assert_eq!(menu_item_at(&heights, &sep, 5, 702, 338, 5 + 701), 39);
        // Reveal: End row 39 (top 1014) from scroll 0 lands
        // exactly at max_scroll; Home row 0 returns to 0; a
        // visible row does not move the offset.
        assert_eq!(menu_reveal(0, 702, 1014, 26, 338), 338);
        assert_eq!(menu_reveal(338, 702, 0, 26, 338), 0);
        assert_eq!(menu_reveal(100, 702, 260, 26, 338), 100);
        // Separator rows are not hit.
        let h2 = vec![26, 9, 26];
        let s2 = vec![false, true, false];
        assert_eq!(menu_item_at(&h2, &s2, 5, 61, 0, 5 + 26 + 4), -1);
        assert_eq!(menu_item_at(&h2, &s2, 5, 61, 0, 5 + 26 + 9), 2);
    }

    #[test]
    fn menu_keyboard_step_wrap_page_and_ends() {
        let mut act = vec![true; 40];
        act[4] = false; // separator/disabled
        assert_eq!(menu_step(&act, 39, 1), 0); // Down wraps
        assert_eq!(menu_step(&act, 0, -1), 39); // Up wraps
        assert_eq!(menu_step(&act, 3, 1), 5); // skips disabled
        assert_eq!(menu_step(&act, 0, 27), 27); // PageDown
        assert_eq!(menu_step(&act, 39, -27), 12); // PageUp
        assert_eq!(menu_step(&act, 10, 40), 39); // End
        assert_eq!(menu_step(&act, 10, -40), 0); // Home
        assert_eq!(menu_step(&[false, false], 0, 1), -1);
        // Wheel: natural default (factor -1) button 4 down.
        assert_eq!(menu_wheel_delta(4, 26, -1.0), 78);
        assert_eq!(menu_wheel_delta(5, 26, -1.0), -78);
        assert_eq!(menu_wheel_delta(4, 26, 1.0), -78);
    }
}
