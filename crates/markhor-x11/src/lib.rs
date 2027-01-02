// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-x11: X11 connection helpers, atoms, ARGB visuals, window creation and
//! Xcursor theme support for Markhor, built on x11rb.

use x11rb::connection::Connection;
use x11rb::protocol::render::{self, PictType};
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

pub type Conn = RustConnection;
pub type Win = Window;

pub fn connect() -> Result<(Conn, usize), String> {
    let (conn, screen) = RustConnection::connect(None).map_err(|e| e.to_string())?;
    Ok((conn, screen))
}

/// Block until the X connection is readable or `timeout_ms`
/// elapses (perf round 2026-12-23). Every shell/app loop used
/// to `poll_for_event` + `sleep(8..30 ms)`: idle wakeups
/// measured 183/s (Dock), 135/s (panel), 57/s (WM), 45/s
/// (launcher) on a 2-core box, and input still waited out the
/// sleep on average half its length. Waiting on the socket
/// makes input land immediately AND lets idle timeouts grow
/// to the cadence of the periodic work behind them (theme
/// poll, clock minute, housekeeping) instead of the frame
/// cadence. Callers must drain `poll_for_event` first: x11rb
/// buffers events internally, so a buffered event does not
/// make the socket readable (the loops all poll first, then
/// wait only on an empty queue).
pub fn wait_readable(conn: &Conn, timeout_ms: u64) {
    wait_readable_fds(conn, &[], timeout_ms);
}

/// [`wait_readable`] plus extra fds (a [`WakePipe`] read end,
/// so an IPC thread can cut the wait short the instant a
/// command lands instead of at the next timeout).
pub fn wait_readable_fds(conn: &Conn, extra_fds: &[i32], timeout_ms: u64) {
    use std::os::unix::io::AsRawFd;
    #[repr(C)]
    struct PollFd { fd: i32, events: i16, revents: i16 }
    extern "C" { fn poll(fds: *mut PollFd, nfds: u64, timeout: i32) -> i32; }
    const POLLIN: i16 = 0x1;
    let mut fds: Vec<PollFd> = Vec::with_capacity(extra_fds.len() + 1);
    fds.push(PollFd { fd: conn.stream().as_raw_fd(), events: POLLIN, revents: 0 });
    for fd in extra_fds {
        if *fd >= 0 {
            fds.push(PollFd { fd: *fd, events: POLLIN, revents: 0 });
        }
    }
    let _ = unsafe { poll(fds.as_mut_ptr(), fds.len() as u64, timeout_ms.min(i32::MAX as u64) as i32) };
}

/// Self-pipe an IPC/background thread uses to wake a loop
/// blocked in [`wait_readable_fds`]. `wake` is callable from
/// any thread; the loop calls `drain` after each wait.
pub struct WakePipe {
    read_fd: i32,
    write_fd: i32,
}

impl WakePipe {
    pub fn new() -> Option<WakePipe> {
        extern "C" { fn pipe2(fds: *mut i32, flags: i32) -> i32; }
        const O_NONBLOCK: i32 = 0o4000;
        const O_CLOEXEC: i32 = 0o2000000;
        let mut fds = [-1i32; 2];
        if unsafe { pipe2(fds.as_mut_ptr(), O_NONBLOCK | O_CLOEXEC) } != 0 {
            return None;
        }
        Some(WakePipe { read_fd: fds[0], write_fd: fds[1] })
    }

    pub fn read_fd(&self) -> i32 {
        self.read_fd
    }

    /// A write-end handle for another thread. The pipe stays
    /// open for the process lifetime (shell components never
    /// close it), so the raw fd remains valid.
    pub fn waker(&self) -> WakeHandle {
        WakeHandle(self.write_fd)
    }

    pub fn drain(&self) {
        extern "C" { fn read(fd: i32, buf: *mut std::ffi::c_void, n: usize) -> isize; }
        let mut buf = [0u8; 64];
        while unsafe { read(self.read_fd, buf.as_mut_ptr().cast(), buf.len()) } > 0 {}
    }
}

#[derive(Clone, Copy)]
pub struct WakeHandle(i32);

impl WakeHandle {
    pub fn wake(&self) {
        extern "C" { fn write(fd: i32, buf: *const std::ffi::c_void, n: usize) -> isize; }
        let byte = [1u8];
        // Full pipe = already awake; EAGAIN is fine.
        let _ = unsafe { write(self.0, byte.as_ptr().cast(), 1) };
    }
}

/// Milliseconds since the last user input, from the MIT-SCREEN-SAVER
/// extension's QueryInfo (v0.0.9 — drives the markhor-session idle watcher
/// for the screen saver and the idle lock). None when the extension
/// or the query is unavailable on this server.
pub fn idle_ms(conn: &Conn, root: Window) -> Option<u32> {
    use x11rb::protocol::screensaver::ConnectionExt as _;
    conn.screensaver_query_info(root)
        .ok()?
        .reply()
        .ok()
        .map(|info| info.ms_since_user_input)
}

pub fn root(conn: &Conn, screen: usize) -> Window {
    conn.setup().roots[screen].root
}

pub fn screen_size(conn: &Conn, screen: usize) -> (u16, u16) {
    // LIVE root geometry, never the connect-time setup snapshot:
    // after a RANDR resize (xrandr, xorgxrdp client resize) the
    // setup struct still reports the ORIGINAL size, which left the
    // whole shell laid out for a screen that no longer existed
    // (owner playtest 2026-12-09: "screensize options issues").
    // v0.0.28: cached for 200 ms — every shell loop polls this
    // (panel/dock/wm per iteration) and each call was a
    // GetGeometry round-trip; a RANDR resize is still picked up
    // within 200 ms, far inside any relayout proof's settle.
    thread_local! {
        static CACHE: std::cell::Cell<Option<(Window, std::time::Instant, (u16, u16))>> =
            std::cell::Cell::new(None);
    }
    let root = conn.setup().roots[screen].root;
    if let Some((r, at, size)) = CACHE.with(|c| c.get()) {
        if r == root && at.elapsed() < std::time::Duration::from_millis(200) {
            return size;
        }
    }
    let size = (|| {
        if let Ok(geo) = conn.get_geometry(root) {
            if let Ok(reply) = geo.reply() {
                if reply.width > 0 && reply.height > 0 {
                    return (reply.width, reply.height);
                }
            }
        }
        let s = &conn.setup().roots[screen];
        (s.width_in_pixels, s.height_in_pixels)
    })();
    CACHE.with(|c| c.set(Some((root, std::time::Instant::now(), size))));
    size
}

/// R28: one physical monitor (RandR CRTC rect).
/// Everything used to lay out against the whole X screen,
/// so on two monitors the panel spanned both, the Dock
/// centred on the bezel, banners sat on the far monitor
/// and maximise/fullscreen stretched across both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Monitor {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub primary: bool,
}

impl Monitor {
    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.x + self.w
            && py >= self.y && py < self.y + self.h
    }
    pub fn right(&self) -> i32 { self.x + self.w }
    pub fn bottom(&self) -> i32 { self.y + self.h }
}

/// Monitor containing a point; nearest centre when the
/// point is in a dead zone between monitors.
pub fn monitor_at(monitors: &[Monitor], px: i32, py: i32)
    -> Option<Monitor>
{
    if let Some(m) = monitors.iter().find(|m| m.contains(px, py)) {
        return Some(*m);
    }
    monitors.iter().min_by_key(|m| {
        let dx = (m.x + m.w / 2 - px) as i64;
        let dy = (m.y + m.h / 2 - py) as i64;
        dx * dx + dy * dy
    }).copied()
}

pub fn primary_of(monitors: &[Monitor]) -> Option<Monitor> {
    monitors.iter().find(|m| m.primary).copied()
        .or_else(|| monitors.first().copied())
}

/// Parse MARKHOR_MONITORS="x,y,w,h;x,y,w,h" (first =
/// primary). Proof seam (Xvfb has one output), same
/// disclosed pattern as MARKHOR_GREETER_GEOMETRY.
pub fn parse_monitors_env(v: &str) -> Vec<Monitor> {
    let mut out: Vec<Monitor> = Vec::new();
    for (i, part) in v.split(';').enumerate() {
        let nums: Vec<i32> = part.split(',')
            .filter_map(|n| n.trim().parse().ok()).collect();
        if nums.len() == 4 && nums[2] > 0 && nums[3] > 0 {
            let m = Monitor { x: nums[0], y: nums[1],
                w: nums[2], h: nums[3], primary: i == 0 };
            if !out.iter().any(|o: &Monitor|
                (o.x, o.y, o.w, o.h) == (m.x, m.y, m.w, m.h)) {
                out.push(m);
            }
        }
    }
    out
}

/// Live monitor list via RandR (cached 1 s; shell loops
/// poll geometry). Mirrored outputs dedupe to one rect.
/// Falls back to the whole screen as one monitor.
pub fn monitors(conn: &Conn, screen: usize) -> Vec<Monitor> {
    if let Ok(v) = std::env::var("MARKHOR_MONITORS") {
        let parsed = parse_monitors_env(&v);
        if !parsed.is_empty() {
            return parsed;
        }
    }
    thread_local! {
        static CACHE: std::cell::RefCell<Option<(Window,
            std::time::Instant, Vec<Monitor>)>> =
            const { std::cell::RefCell::new(None) };
    }
    let root = conn.setup().roots[screen].root;
    if let Some(hit) = CACHE.with(|c| {
        c.borrow().as_ref().and_then(|(r, at, mons)| {
            (*r == root
                && at.elapsed() < std::time::Duration::from_secs(1))
                .then(|| mons.clone())
        })
    }) {
        return hit;
    }
    let mons = monitors_uncached(conn, screen, root);
    CACHE.with(|c| *c.borrow_mut() =
        Some((root, std::time::Instant::now(), mons.clone())));
    mons
}

fn monitors_uncached(conn: &Conn, screen: usize, root: Window)
    -> Vec<Monitor>
{
    use x11rb::protocol::randr::ConnectionExt as _;
    let fallback = || {
        let (sw, sh) = screen_size(conn, screen);
        vec![Monitor { x: 0, y: 0, w: sw as i32, h: sh as i32,
                       primary: true }]
    };
    let Some(res) = conn.randr_get_screen_resources_current(root)
        .ok().and_then(|c| c.reply().ok()) else { return fallback() };
    let primary_output = conn.randr_get_output_primary(root)
        .ok().and_then(|c| c.reply().ok()).map(|r| r.output).unwrap_or(0);
    let mut out: Vec<Monitor> = Vec::new();
    for output in res.outputs {
        let Some(info) = conn.randr_get_output_info(output, res.config_timestamp)
            .ok().and_then(|c| c.reply().ok()) else { continue };
        if info.crtc == 0 {
            continue;
        }
        let Some(crtc) = conn.randr_get_crtc_info(info.crtc, res.config_timestamp)
            .ok().and_then(|c| c.reply().ok()) else { continue };
        if crtc.width == 0 || crtc.height == 0 {
            continue;
        }
        let m = Monitor {
            x: crtc.x as i32, y: crtc.y as i32,
            w: crtc.width as i32, h: crtc.height as i32,
            primary: output == primary_output,
        };
        // Mirror: same rect from two outputs = one monitor
        // (primary flag wins).
        if let Some(existing) = out.iter_mut().find(|o: &&mut Monitor|
            (o.x, o.y, o.w, o.h) == (m.x, m.y, m.w, m.h)) {
            existing.primary |= m.primary;
        } else {
            out.push(m);
        }
    }
    if out.is_empty() {
        return fallback();
    }
    if !out.iter().any(|m| m.primary) {
        out[0].primary = true;
    }
    out
}

/// r300fix: rect centred on ONE monitor (not the whole
/// X screen — multi-head popups centred on the bezel).
/// Size clamped inside the monitor with an 8px margin.
pub fn centered_rect(mon: Monitor, w: i32, h: i32) -> (i32, i32, i32, i32) {
    let w = w.clamp(1, (mon.w - 16).max(1));
    let h = h.clamp(1, (mon.h - 16).max(1));
    (mon.x + (mon.w - w) / 2, mon.y + (mon.h - h) / 2, w, h)
}

/// The primary monitor (panel/Dock/banners live here).
pub fn primary_monitor(conn: &Conn, screen: usize) -> Monitor {
    let mons = monitors(conn, screen);
    primary_of(&mons).unwrap_or(Monitor {
        x: 0, y: 0, w: 1280, h: 800, primary: true })
}

/// v0.0.229: current Place index from the root
/// _NET_CURRENT_DESKTOP property (0 when unset / no WM).
/// Lock, saver and Settings read it so per-Place
/// wallpaper scope means the Space the user is on.
pub fn current_desktop(conn: &Conn, screen: usize) -> usize {
    let root = root(conn, screen);
    let Ok(cookie) = conn.intern_atom(false, b"_NET_CURRENT_DESKTOP") else {
        return 0;
    };
    let Ok(reply) = cookie.reply() else { return 0 };
    if let Ok(cookie) = conn.get_property(false, root, reply.atom, AtomEnum::CARDINAL, 0, 1) {
        if let Ok(prop) = cookie.reply() {
            if prop.value.len() >= 4 {
                return u32::from_le_bytes([prop.value[0], prop.value[1], prop.value[2], prop.value[3]]) as usize;
            }
        }
    }
    0
}

macro_rules! atoms {
    ($($name:ident => $s:expr),* $(,)?) => {
        #[derive(Debug, Clone)]
        pub struct Atoms { $( pub $name: Atom, )* }
        impl Atoms {
            pub fn load(conn: &Conn) -> Result<Atoms, String> {
                Ok(Atoms { $( $name: conn.intern_atom(false, $s).map_err(|e| e.to_string())?.reply().map_err(|e| e.to_string())?.atom, )* })
            }
        }
    };
}

atoms! {
    wm_protocols => b"WM_PROTOCOLS",
    wm_delete_window => b"WM_DELETE_WINDOW",
    wm_take_focus => b"WM_TAKE_FOCUS",
    wm_state => b"WM_STATE",
    wm_change_state => b"WM_CHANGE_STATE",
    net_wm_name => b"_NET_WM_NAME",
    utf8_string => b"UTF8_STRING",
    net_wm_state => b"_NET_WM_STATE",
    net_wm_state_maximized_horz => b"_NET_WM_STATE_MAXIMIZED_HORZ",
    net_wm_state_maximized_vert => b"_NET_WM_STATE_MAXIMIZED_VERT",
    net_wm_state_hidden => b"_NET_WM_STATE_HIDDEN",
    net_wm_state_fullscreen => b"_NET_WM_STATE_FULLSCREEN",
    net_wm_state_above => b"_NET_WM_STATE_ABOVE",
    net_wm_state_skip_taskbar => b"_NET_WM_STATE_SKIP_TASKBAR",
    net_wm_state_modal => b"_NET_WM_STATE_MODAL",
    net_active_window => b"_NET_ACTIVE_WINDOW",
    net_client_list => b"_NET_CLIENT_LIST",
    net_client_list_stacking => b"_NET_CLIENT_LIST_STACKING",
    net_current_desktop => b"_NET_CURRENT_DESKTOP",
    net_number_of_desktops => b"_NET_NUMBER_OF_DESKTOPS",
    net_desktop_names => b"_NET_DESKTOP_NAMES",
    net_wm_desktop => b"_NET_WM_DESKTOP",
    net_workarea => b"_NET_WORKAREA",
    net_frame_extents => b"_NET_FRAME_EXTENTS",
    net_supported => b"_NET_SUPPORTED",
    net_supporting_wm_check => b"_NET_SUPPORTING_WM_CHECK",
    net_wm_window_type => b"_NET_WM_WINDOW_TYPE",
    net_wm_window_type_dock => b"_NET_WM_WINDOW_TYPE_DOCK",
    net_wm_window_type_desktop => b"_NET_WM_WINDOW_TYPE_DESKTOP",
    net_wm_window_type_notification => b"_NET_WM_WINDOW_TYPE_NOTIFICATION",
    net_wm_window_type_dialog => b"_NET_WM_WINDOW_TYPE_DIALOG",
    net_wm_strut_partial => b"_NET_WM_STRUT_PARTIAL",
    net_wm_moveresize => b"_NET_WM_MOVERESIZE",
    net_moveresize_window => b"_NET_MOVERESIZE_WINDOW",
    net_wm_ping => b"_NET_WM_PING",
    net_wm_sync_request => b"_NET_WM_SYNC_REQUEST",
    net_wm_sync_request_counter => b"_NET_WM_SYNC_REQUEST_COUNTER",
    net_wm_user_time => b"_NET_WM_USER_TIME",
    wm_transient_for => b"WM_TRANSIENT_FOR",
    motif_wm_hints => b"_MOTIF_WM_HINTS",
    net_close_window => b"_NET_CLOSE_WINDOW",
    net_request_frame_extents => b"_NET_REQUEST_FRAME_EXTENTS",
    net_wm_window_type_normal => b"_NET_WM_WINDOW_TYPE_NORMAL",
    xrootpmap_id => b"_XROOTPMAP_ID",
    markhor_compositor => b"_MARKHOR_COMPOSITOR",
    markhor_compositor_overlay => b"_MARKHOR_COMPOSITOR_OVERLAY",
    markhor_damage_count => b"_MARKHOR_DAMAGE_COUNT",
    markhor_last_paint_area => b"_MARKHOR_LAST_PAINT_AREA",
    markhor_cursor => b"_MARKHOR_CURSOR",
    markhor_cursor_size => b"_MARKHOR_CURSOR_SIZE",
    markhor_cmd => b"_MARKHOR_CMD",
    markhor_app_name => b"_MARKHOR_APP_NAME",
    markhor_last_anim_ms => b"_MARKHOR_LAST_ANIM_MS",
    markhor_lock => b"_MARKHOR_LOCK",
}

/// Find a depth-32 ARGB visual on the screen, creating a colormap for it.
///
/// IMPORTANT (hard-won bug, old build): any window created with a depth-32
/// visual MUST pass `border_pixel = 0` in its CreateWindowAux. Without it
/// the X server rejects the CreateWindow request asynchronously with
/// BadMatch and the window silently never exists — the old Markhor panel and
/// dock printed READY while having no windows at all. Always create ARGB
/// windows through [`create_argb_window`], which enforces the rule.
pub fn argb_visual(conn: &Conn, screen: usize) -> Option<(Visualid, Colormap)> {
    let s = &conn.setup().roots[screen];
    for depth in &s.allowed_depths {
        if depth.depth == 32 {
            for v in &depth.visuals {
                if v.class == VisualClass::TRUE_COLOR && v.bits_per_rgb_value >= 8 {
                    let cmap = conn.generate_id().ok()?;
                    if conn
                        .create_colormap(ColormapAlloc::NONE, cmap, s.root, v.visual_id)
                        .is_ok()
                    {
                        return Some((v.visual_id, cmap));
                    }
                }
            }
        }
    }
    None
}

/// Create a depth-32 ARGB window. Enforces the border_pixel rule documented
/// on [`argb_visual`]. Background pixel 0 (transparent): the
/// caller paints its own card/shadow into the window.
#[allow(clippy::too_many_arguments)]
pub fn create_argb_window(
    conn: &Conn,
    screen: usize,
    parent: Window,
    x: i16,
    y: i16,
    w: u16,
    h: u16,
    visual: Visualid,
    colormap: Colormap,
    event_mask: EventMask,
    override_redirect: bool,
) -> Result<Window, String> {
    create_argb_window_bg(conn, screen, parent, x, y, w, h, visual, colormap, event_mask, override_redirect, 0)
}

/// [`create_argb_window`] with an opaque theme-surface
/// background pixel (v0.0.151): a popup that maps before its
/// first present lands exposes the surface colour instead of
/// transparent-black (comp-off) / a black card (comp-on) —
/// the Control Hub black-flash. The pixel is 0xFF_RRGGBB;
/// shaped margins stay clipped by the bounding shape, and
/// the first present overwrites the fill with the real
/// (possibly translucent) card. Pass the theme surface pixel.
#[allow(clippy::too_many_arguments)]
pub fn create_argb_window_bg(
    conn: &Conn,
    screen: usize,
    parent: Window,
    x: i16,
    y: i16,
    w: u16,
    h: u16,
    visual: Visualid,
    colormap: Colormap,
    event_mask: EventMask,
    override_redirect: bool,
    bg_pixel: u32,
) -> Result<Window, String> {
    let _ = screen;
    // 0.1.1 (real-server black Dock corners, minimal-probe
    // proven 2026-12-17): when the compositor decision is
    // known OFF, create depth-24, not ARGB. On Ubuntu 22.04's
    // Xorg 21.1.4 a depth-32 window's rectangle is painted
    // black outside its bounding shape whatever the client
    // does (correct shape rects, GC clip, direct PutImage,
    // no backing store, background None — all black in the
    // probe); the identical depth-24 window clips correctly.
    // Newer Xorg clips ARGB too, which hid this from local
    // proofs. Comp-off surfaces are opaque shaped cards by
    // design (mg == 0), so depth-24 loses nothing; comp-on
    // and decision-unknown keep ARGB transparency/shadows.
    let root = geometry(conn, parent).map(|g| g.root).unwrap_or(parent);
    if comp_decision(conn, root) == Some(true) {
        return create_window_bg(conn, parent, x, y, w, h, event_mask, override_redirect, Some(bg_pixel & 0x00ff_ffff));
    }
    let win = conn.generate_id().map_err(|e| e.to_string())?;
    let aux = CreateWindowAux::new()
        .border_pixel(0) // REQUIRED for foreign-depth visuals; see argb_visual docs
        // v0.0.59: keep top-left contents across a resize
        // (default ForgetGravity discards them and exposes the
        // whole window per resize step, forcing full presents).
        .bit_gravity(Gravity::NORTH_WEST)
        // v0.0.151: backing store — when a window above moves
        // or closes, the server repaints the vacated area from
        // retained contents instead of filling it undefined
        // (black/white) until the app's next poll redraws.
        // That vacated-area fill is the comp-off movement
        // flash; comp-on redirection already retains pixmaps.
        .backing_store(BackingStore::ALWAYS)
        .background_pixel(bg_pixel)
        .colormap(colormap)
        .event_mask(event_mask)
        .override_redirect(override_redirect as u32);
    conn.create_window(32, win, parent, x, y, w.max(1), h.max(1), 0, WindowClass::INPUT_OUTPUT, visual, &aux)
        .map_err(|e| e.to_string())?;
    Ok(win)
}

/// Create a normal depth-24 (CopyFromParent) window with no
/// background pixel: exposed areas are undefined (white or
/// black depending on the server) until the first present.
/// App windows should use [`create_window_bg`] with the theme
/// surface pixel instead (v0.0.151).
#[allow(clippy::too_many_arguments)]
pub fn create_window(
    conn: &Conn,
    parent: Window,
    x: i16,
    y: i16,
    w: u16,
    h: u16,
    event_mask: EventMask,
    override_redirect: bool,
) -> Result<Window, String> {
    create_window_bg(conn, parent, x, y, w, h, event_mask, override_redirect, None)
}

/// [`create_window`] with a theme-surface background pixel:
/// the server fills newly exposed areas (map before first
/// draw, resize growth, uncover) with the surface colour, so
/// the comp-off/RDP path never shows a white/black expose
/// flash while the app's strip present is in flight.
#[allow(clippy::too_many_arguments)]
pub fn create_window_bg(
    conn: &Conn,
    parent: Window,
    x: i16,
    y: i16,
    w: u16,
    h: u16,
    event_mask: EventMask,
    override_redirect: bool,
    bg_pixel: Option<u32>,
) -> Result<Window, String> {
    let win = conn.generate_id().map_err(|e| e.to_string())?;
    let mut aux = CreateWindowAux::new()
        .bit_gravity(Gravity::NORTH_WEST) // see create_argb_window
        .backing_store(BackingStore::ALWAYS) // v0.0.151, see above
        .event_mask(event_mask)
        .override_redirect(override_redirect as u32);
    if let Some(px) = bg_pixel {
        aux = aux.background_pixel(px);
    }
    conn.create_window(
        0, // depth 0 = CopyFromParent
        win,
        parent,
        x,
        y,
        w.max(1),
        h.max(1),
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &aux,
    )
    .map_err(|e| e.to_string())?;
    Ok(win)
}

/// Set a window's background pixel (theme surface colour):
/// exposed areas fill with it instead of undefined white/black.
/// The WM applies this to every framed depth-24 client at
/// manage time and on theme change (v0.0.151), so third-party
/// windows get the same no-flash expose behaviour as Markhor apps.
pub fn set_background_pixel(conn: &Conn, win: Window, pixel: u32) {
    let _ = conn.change_window_attributes(
        win,
        &ChangeWindowAttributesAux::new()
            .background_pixel(pixel)
            // v0.0.151: retain obscured contents so vacated
            // areas repaint instantly (see create helpers).
            .backing_store(BackingStore::ALWAYS),
    );
}

pub fn set_str_property(conn: &Conn, win: Window, atom: Atom, ty: Atom, value: &str) {
    let _ = conn.change_property(
        PropMode::REPLACE,
        win,
        atom,
        ty,
        8,
        value.len() as u32,
        value.as_bytes(),
    );
}

pub fn set_cardinal(conn: &Conn, win: Window, atom: Atom, values: &[u32]) {
    let _ = conn.change_property32(PropMode::REPLACE, win, atom, AtomEnum::CARDINAL, values);
}

/// Set a property whose type is WINDOW (EWMH window lists).
pub fn set_window_list(conn: &Conn, win: Window, atom: Atom, values: &[u32]) {
    let _ = conn.change_property32(PropMode::REPLACE, win, atom, AtomEnum::WINDOW, values);
}

pub fn get_cardinals(conn: &Conn, win: Window, atom: Atom) -> Vec<u32> {
    // AnyPropertyType: EWMH lists are typed WINDOW, counters CARDINAL; the
    // caller just wants the u32 values either way.
    match conn.get_property(false, win, atom, AtomEnum::ANY, 0, 64) {
        Ok(cookie) => match cookie.reply() {
            Ok(reply) => reply.value32().map(|i| i.collect()).unwrap_or_default(),
            Err(_) => Vec::new(),
        },
        Err(_) => Vec::new(),
    }
}

/// Item I5: true when NO compositor is active on this root.
/// markhor-wm publishes _MARKHOR_COMPOSITOR=1 only when its COMP_DECISION
/// turned the compositor on; 0 (decision off / init failed) and
/// a missing property (no markhor-wm at all — standalone apps) both
/// mean uncomposited, and on an uncomposited server an ARGB
/// window's transparent regions render BLACK on the raw
/// framebuffer. Shell components use this to paint opaque
/// wallpaper backdrops (Dock, widgets) and to drop popup
/// shadow margins (context menus).
/// The WM's compositor decision if published yet:
/// Some(true) = comp OFF, Some(false) = comp ON, None = WM
/// has not published _MARKHOR_COMPOSITOR (startup race).
pub fn comp_decision(conn: &Conn, root: Window) -> Option<bool> {
    let atom = conn.intern_atom(false, b"_MARKHOR_COMPOSITOR").ok()?.reply().ok()?.atom;
    get_cardinals(conn, root, atom).first().map(|v| *v != 1)
}

/// Wait (bounded) for the WM compositor decision so a shell
/// surface picks the right window depth at creation (0.1.1:
/// depth-24 comp-off, ARGB comp-on). Session spawns the WM
/// first, so this normally returns immediately.
pub fn wait_comp_decision(conn: &Conn, root: Window) {
    for _ in 0..100 {
        if comp_decision(conn, root).is_some() { return; }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// 0.1.4: delete any compositor decision left on the root by
/// a PREVIOUS session in the same X server. The server only
/// resets when its last client leaves, so a session restart
/// with an app still connected kept _MARKHOR_COMPOSITOR=0
/// from a comp-off session: wait_comp_decision returned
/// instantly, the Dock created a depth-24 window, and the
/// new comp-on session then drew its shadow halo into a
/// window with no alpha — an opaque black slab around the
/// card (23,944 near-black px measured, stage-3 proof).
/// Session calls this before spawning anything; the WM calls
/// it at startup too, so a WM-only restart also re-decides
/// cleanly. Components then genuinely wait for the new WM.
pub fn clear_comp_decision(conn: &Conn, root: Window) {
    for name in [&b"_MARKHOR_COMPOSITOR"[..], b"_MARKHOR_COMP_OFF", b"_MARKHOR_COMPOSITOR_OVERLAY"] {
        if let Ok(c) = conn.intern_atom(false, name) {
            if let Ok(r) = c.reply() {
                let _ = conn.delete_property(root, r.atom);
            }
        }
    }
    let _ = conn.flush();
}

pub fn comp_off(conn: &Conn, root: Window) -> bool {
    // v0.0.28: atom + value cached (200 ms TTL). This was TWO
    // round-trips per call and shell loops/draws call it per
    // iteration/frame — a measurable slice of idle CPU and of
    // every Dock/panel redraw. The compositor decision flips at
    // most once at startup; 200 ms staleness is invisible.
    thread_local! {
        static CACHE: std::cell::Cell<Option<(Window, Atom, std::time::Instant, bool)>> =
            std::cell::Cell::new(None);
    }
    if let Some((r, _, at, v)) = CACHE.with(|c| c.get()) {
        if r == root && at.elapsed() < std::time::Duration::from_millis(200) {
            return v;
        }
    }
    let cached_atom = CACHE.with(|c| c.get()).map(|(_, a, _, _)| a).unwrap_or(0);
    let atom = if cached_atom != 0 {
        cached_atom
    } else {
        match conn.intern_atom(false, b"_MARKHOR_COMPOSITOR") {
            Ok(c) => match c.reply() {
                Ok(r) => r.atom,
                Err(_) => return false,
            },
            Err(_) => return false,
        }
    };
    let v = get_cardinals(conn, root, atom).first().copied().unwrap_or(0) != 1;
    CACHE.with(|c| c.set(Some((root, atom, std::time::Instant::now(), v))));
    v
}

/// Item P8 (v0.0.14): the shared popup epoch. Every shell popup
/// (panel dropdown, Control Hub, Moonlight, Markpad,
/// Notice Center, app context menus) bumps the cardinal
/// `_MARKHOR_POPUP_EPOCH` on the root when it opens; every owner that
/// watches root PropertyNotify closes its own popup when the
/// epoch moves past the value it set. That is what enforces
/// "one popup at a time" across separate processes without a
/// session bus.
pub fn popup_epoch_atom(conn: &Conn) -> Atom {
    conn.intern_atom(false, b"_MARKHOR_POPUP_EPOCH")
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|r| r.atom)
        .unwrap_or(0)
}

pub fn popup_epoch(conn: &Conn, root: Window) -> u32 {
    let atom = popup_epoch_atom(conn);
    if atom == 0 {
        return 0;
    }
    get_cardinals(conn, root, atom).first().copied().unwrap_or(0)
}

/// Bump the epoch and return the new value (the caller's own
/// epoch — it closes when the stored value differs).
pub fn bump_popup_epoch(conn: &Conn, root: Window, _atoms: &Atoms) -> u32 {
    let atom = popup_epoch_atom(conn);
    if atom == 0 {
        return 0;
    }
    let next = popup_epoch(conn, root) + 1;
    let _ = conn.change_property32(PropMode::REPLACE, root, atom, AtomEnum::CARDINAL, &[next]);
    let _ = conn.flush();
    next
}

/// Item P8: grab the pointer on a popup window so a click
/// ANYWHERE reaches the popup's owner (owner_events = false):
/// the owner closes on an outside press and consumes it, which
/// is the macOS dismissal behaviour. Returns false when another
/// grab is already active — callers fall back to their previous
/// behaviour rather than failing to open.
pub fn grab_popup_pointer(conn: &Conn, win: Window) -> bool {
    let mask = EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
    match conn.grab_pointer(
        false,
        win,
        mask,
        GrabMode::ASYNC,
        GrabMode::ASYNC,
        0u32,
        0u32,
        Time::CURRENT_TIME,
    ) {
        Ok(cookie) => matches!(cookie.reply(), Ok(r) if r.status == GrabStatus::SUCCESS),
        Err(_) => false,
    }
}

pub fn ungrab_popup_pointer(conn: &Conn) {
    let _ = conn.ungrab_pointer(Time::CURRENT_TIME);
    let _ = conn.flush();
}

pub fn get_text_property(conn: &Conn, win: Window, atom: Atom, atoms: &Atoms) -> Option<String> {
    for ty in [atoms.utf8_string, u32::from(AtomEnum::STRING)] {
        if let Ok(cookie) = conn.get_property(false, win, atom, ty, 0, 4096) {
            if let Ok(reply) = cookie.reply() {
                if reply.value_len > 0 {
                    return Some(String::from_utf8_lossy(&reply.value).to_string());
                }
            }
        }
    }
    None
}

pub fn window_title(conn: &Conn, win: Window, atoms: &Atoms) -> String {
    get_text_property(conn, win, atoms.net_wm_name, atoms)
        .or_else(|| get_text_property(conn, win, u32::from(AtomEnum::WM_NAME), atoms))
        .unwrap_or_default()
}

pub fn window_class(conn: &Conn, win: Window) -> (String, String) {
    if let Ok(cookie) = conn.get_property(false, win, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 4096) {
        if let Ok(reply) = cookie.reply() {
            let parts: Vec<String> = reply
                .value
                .split(|b| *b == 0)
                .filter(|s| !s.is_empty())
                .map(|s| String::from_utf8_lossy(s).to_string())
                .collect();
            return (
                parts.first().cloned().unwrap_or_default(),
                parts.get(1).cloned().unwrap_or_default(),
            );
        }
    }
    (String::new(), String::new())
}

pub fn geometry(conn: &Conn, win: Window) -> Option<GetGeometryReply> {
    conn.get_geometry(win).ok()?.reply().ok()
}

/// Find the Render pictformat for a given depth (preferring a direct-alpha
/// format when `alpha` is set).
pub fn find_pict_format(conn: &Conn, depth: u8, alpha: bool) -> Option<render::Pictformat> {
    // 2026-12-19: cached — pict formats never change for a
    // server, and this was a synchronous QueryPictFormats
    // (a large reply) on EVERY picture creation.
    thread_local! {
        static CACHE: std::cell::RefCell<std::collections::HashMap<(u8, bool), Option<render::Pictformat>>> =
            std::cell::RefCell::new(std::collections::HashMap::new());
    }
    if let Some(v) = CACHE.with(|c| c.borrow().get(&(depth, alpha)).copied()) {
        return v;
    }
    let found = find_pict_format_uncached(conn, depth, alpha);
    CACHE.with(|c| c.borrow_mut().insert((depth, alpha), found));
    found
}

fn find_pict_format_uncached(conn: &Conn, depth: u8, alpha: bool) -> Option<render::Pictformat> {
    let formats = render::query_pict_formats(conn).ok()?.reply().ok()?;
    for f in &formats.formats {
        if f.depth == depth && f.type_ == PictType::DIRECT {
            if alpha && f.direct.alpha_mask == 0 {
                continue;
            }
            if !alpha {
                return Some(f.id);
            }
            return Some(f.id);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Xcursor themes
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct CursorImage {
    pub width: u32,
    pub height: u32,
    pub xhot: u32,
    pub yhot: u32,
    pub pixels: Vec<u32>, // ARGB, host order as stored in the file
}

/// Parse one Xcursor file and return the image closest to `want_size`.
pub fn parse_xcursor(data: &[u8], want_size: u32) -> Option<CursorImage> {
    fn u32le(b: &[u8], off: usize) -> Option<u32> {
        b.get(off..off + 4)
            .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    if data.len() < 16 || &data[0..4] != b"Xcur" {
        return None;
    }
    let header_len = u32le(data, 4)? as usize;
    let ntoc = u32le(data, 12)? as usize;
    let mut best: Option<(u32, usize)> = None; // (nominal size, file offset)
    for i in 0..ntoc {
        let off = header_len + i * 12;
        let typ = u32le(data, off)?;
        let subtype = u32le(data, off + 4)?;
        let pos = u32le(data, off + 8)? as usize;
        if typ == 0xfffd_0002 {
            let diff = subtype.abs_diff(want_size);
            match best {
                Some((bs, _)) if bs.abs_diff(want_size) <= diff => {}
                _ => best = Some((subtype, pos)),
            }
        }
    }
    let (_, pos) = best?;
    let width = u32le(data, pos + 16)?;
    let height = u32le(data, pos + 20)?;
    let xhot = u32le(data, pos + 24)?;
    let yhot = u32le(data, pos + 28)?;
    let start = pos + 36;
    let count = (width * height) as usize;
    let mut pixels = Vec::with_capacity(count);
    for i in 0..count {
        pixels.push(u32le(data, start + i * 4)?);
    }
    Some(CursorImage {
        width,
        height,
        xhot,
        yhot,
        pixels,
    })
}

/// A loaded cursor theme: maps cursor names to X cursor resources.
pub struct CursorTheme {
    pub name: String,
    /// S14-140/171: keyed by (name, size) — keying by name
    /// alone returned the OLD-size cursor resource forever,
    /// so even a re-apply at a new size changed nothing.
    cache: std::collections::HashMap<(String, u32), Cursor>,
    dirs: Vec<std::path::PathBuf>,
}

impl CursorTheme {
    pub fn load(theme_name: &str) -> CursorTheme {
        let mut dirs = Vec::new();
        if let Ok(home) = std::env::var("HOME") {
            dirs.push(std::path::PathBuf::from(format!("{}/.icons/{}/cursors", home, theme_name)));
            dirs.push(std::path::PathBuf::from(format!("{}/.local/share/icons/{}/cursors", home, theme_name)));
        }
        dirs.push(std::path::PathBuf::from(format!("/usr/share/icons/{}/cursors", theme_name)));
        dirs.push(std::path::PathBuf::from(format!("/usr/share/markhor/icons/{}/cursors", theme_name)));
        // Development fallback: the repository's bundled cursor theme.
        if let Ok(cwd) = std::env::current_dir() {
            dirs.push(cwd.join(format!("assets/cursors/{}/cursors", theme_name)));
        }
        CursorTheme {
            name: theme_name.to_string(),
            cache: std::collections::HashMap::new(),
            dirs,
        }
    }

    fn find_file(&self, cursor_name: &str) -> Option<Vec<u8>> {
        for d in &self.dirs {
            let p = d.join(cursor_name);
            if let Ok(data) = std::fs::read(&p) {
                return Some(data);
            }
        }
        None
    }

    /// Get (creating on first use) the X cursor for a logical name such as
    /// "left_ptr", "pointer", "text", "ns-resize", "nwse-resize".
    /// Falls back to the X cursor-font glyphs when the theme lacks the name.
    pub fn get(&mut self, conn: &Conn, name: &str, size: u32) -> Option<Cursor> {
        if let Some(c) = self.cache.get(&(name.to_string(), size)) {
            return Some(*c);
        }
        let aliases: &[&str] = match name {
            "pointer" => &["pointer", "hand2", "hand1"],
            "text" => &["text", "xterm", "ibeam"],
            "ns-resize" => &["ns-resize", "top_side", "sb_v_double_arrow"],
            "ew-resize" => &["ew-resize", "left_side", "sb_h_double_arrow"],
            "nwse-resize" => &["nwse-resize", "top_left_corner", "top_right_corner", "fd_double_arrow"],
            "nesw-resize" => &["nesw-resize", "top_right_corner", "top_left_corner", "bd_double_arrow"],
            "n-resize" => &["n-resize", "top_side", "ns-resize"],
            "s-resize" => &["s-resize", "bottom_side", "ns-resize"],
            "e-resize" => &["e-resize", "right_side", "ew-resize"],
            "w-resize" => &["w-resize", "left_side", "ew-resize"],
            "move" => &["move", "fleur"],
            "not-allowed" => &["not-allowed", "crossed_circle"],
            "wait" => &["wait", "watch"],
            _ => &[name],
        };
        let mut cursor = None;
        'outer: for alias in aliases {
            if let Some(data) = self.find_file(alias) {
                if let Some(img) = parse_xcursor(&data, size) {
                    if let Ok(c) = create_cursor_from_image(conn, &img) {
                        cursor = Some(c);
                        break 'outer;
                    }
                }
            }
        }
        if cursor.is_none() {
            // Cursor-font fallback (font "cursor" glyphs).
            let glyph: u16 = match name {
                "pointer" => 60,       // hand2-ish region of the cursor font
                "text" => 152,         // xterm
                "ns-resize" => 116,    // sb_v_double_arrow
                "ew-resize" => 108,    // sb_h_double_arrow
                "nwse-resize" => 12,   // top_left_corner approx via sizing glyph
                "nesw-resize" => 14,
                "move" => 52,          // fleur
                "wait" => 150,         // watch
                _ => 68,               // left_ptr (X_cursor)
            };
            cursor = create_font_cursor(conn, glyph);
        }
        if let Some(c) = cursor {
            self.cache.insert((name.to_string(), size), c);
        }
        cursor
    }

    /// Apply a cursor to a window and record the logical name in the
    /// `_MARKHOR_CURSOR` property (proof scripts assert on this).
    pub fn apply(&mut self, conn: &Conn, win: Window, name: &str, size: u32, atoms: &Atoms) {
        if let Some(c) = self.get(conn, name, size) {
            let _ = conn.change_window_attributes(win, &ChangeWindowAttributesAux::new().cursor(c));
            let _ = conn.change_property(
                PropMode::REPLACE,
                win,
                atoms.markhor_cursor,
                atoms.utf8_string,
                8,
                name.len() as u32,
                name.as_bytes(),
            );
            // S14-140/171: publish the applied size too, so a
            // live size change is observable (proofs assert it)
            // instead of inferred from the name alone.
            let size_s = size.to_string();
            let _ = conn.change_property(
                PropMode::REPLACE,
                win,
                atoms.markhor_cursor_size,
                atoms.utf8_string,
                8,
                size_s.len() as u32,
                size_s.as_bytes(),
            );
            let _ = conn.flush();
        }
    }
}

fn create_font_cursor(conn: &Conn, glyph: u16) -> Option<Cursor> {
    let font = conn.generate_id().ok()?;
    conn.open_font(font, b"cursor").ok()?;
    let cursor = conn.generate_id().ok()?;
    conn.create_glyph_cursor(cursor, font, font, glyph, glyph + 1, 0, 0, 0, 0xffff, 0xffff, 0xffff)
        .ok()?;
    let _ = conn.close_font(font);
    Some(cursor)
}

fn create_cursor_from_image(conn: &Conn, img: &CursorImage) -> Result<Cursor, String> {
    let screen = 0usize;
    let rt = root(conn, screen);
    let pixmap = conn.generate_id().map_err(|e| e.to_string())?;
    conn.create_pixmap(32, pixmap, rt, img.width as u16, img.height as u16)
        .map_err(|e| e.to_string())?;
    // BGRA byte order for depth-32 ZPixmap data.
    let mut bytes = Vec::with_capacity(img.pixels.len() * 4);
    for p in &img.pixels {
        bytes.extend_from_slice(&p.to_le_bytes());
    }
    let gc = conn.generate_id().map_err(|e| e.to_string())?;
    conn.create_gc(gc, pixmap, &CreateGCAux::new()).map_err(|e| e.to_string())?;
    conn.put_image(
        ImageFormat::Z_PIXMAP,
        pixmap,
        gc,
        img.width as u16,
        img.height as u16,
        0,
        0,
        0,
        32,
        &bytes,
    )
    .map_err(|e| e.to_string())?;
    let _ = conn.free_gc(gc);
    let format = find_pict_format(conn, 32, true).ok_or("no ARGB32 pict format")?;
    let picture = conn.generate_id().map_err(|e| e.to_string())?;
    render::create_picture(conn, picture, pixmap, format, &render::CreatePictureAux::new())
        .map_err(|e| e.to_string())?;
    let cursor = conn.generate_id().map_err(|e| e.to_string())?;
    render::create_cursor(conn, cursor, picture, img.xhot as u16, img.yhot as u16)
        .map_err(|e| e.to_string())?;
    let _ = render::free_picture(conn, picture);
    let _ = conn.free_pixmap(pixmap);
    Ok(cursor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centered_rect_centres_on_monitor() {
        let mon = Monitor { x: 1920, y: 0, w: 1920, h: 1080, primary: true };
        assert_eq!(centered_rect(mon, 400, 200), (2680, 440, 400, 200));
        let (x, y, w, h) = centered_rect(mon, 5000, 5000);
        assert!(x >= mon.x && y >= mon.y && x + w <= mon.x + mon.w && y + h <= mon.y + mon.h);
    }

    #[test]
    fn wake_pipe_wakes_and_drains() {
        let pipe = WakePipe::new().expect("pipe2");
        assert!(pipe.read_fd() >= 0);
        pipe.waker().wake();
        pipe.waker().wake();
        pipe.drain();
        // Drained: a second drain returns at once (nonblocking).
        pipe.drain();
    }

    #[test]
    fn xcursor_rejects_garbage() {
        assert!(parse_xcursor(b"not a cursor file at all", 24).is_none());
        assert!(parse_xcursor(b"Xcur", 24).is_none());
    }

    #[test]
    fn xcursor_parses_minimal_image() {
        // Build a minimal 1-image Xcursor file: 2x2, nominal size 24.
        let mut data = Vec::new();
        data.extend_from_slice(b"Xcur");
        data.extend_from_slice(&16u32.to_le_bytes()); // header len
        data.extend_from_slice(&0x0001_0000u32.to_le_bytes()); // version
        data.extend_from_slice(&1u32.to_le_bytes()); // ntoc
        // toc at 16: type, subtype, pos
        data.extend_from_slice(&0xfffd_0002u32.to_le_bytes());
        data.extend_from_slice(&24u32.to_le_bytes());
        data.extend_from_slice(&28u32.to_le_bytes()); // image chunk at 28
        // image chunk: header 36, type, subtype, version, w, h, xhot, yhot, delay
        data.extend_from_slice(&36u32.to_le_bytes());
        data.extend_from_slice(&0xfffd_0002u32.to_le_bytes());
        data.extend_from_slice(&24u32.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&2u32.to_le_bytes());
        data.extend_from_slice(&2u32.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        for i in 0..4u32 {
            data.extend_from_slice(&(0xff00_0000 + i).to_le_bytes());
        }
        let img = parse_xcursor(&data, 24).expect("parse");
        assert_eq!(img.width, 2);
        assert_eq!(img.pixels.len(), 4);
        assert_eq!(img.xhot, 1);
    }
}
