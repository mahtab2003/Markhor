// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-wm — Phase 1: framing window manager.
//!
//! Frames every manageable top-level window with a macOS-style titlebar
//! (traffic-light buttons, centred title), click-to-focus with pointer
//! replay, move/resize by direct manipulation with per-zone cursors,
//! maximise/minimise, EWMH client lists / active window / workarea, and a
//! small IPC surface (tile / minimise / zoom / close / activate) used by
//! the panel, dock and markhorctl. Compositor, Places and Mission Deck are
//! Phase 2. All geometry comes from markhor-theme metrics tokens.

use std::collections::{HashMap, HashSet};
use x11rb::connection::Connection;
use x11rb::protocol::render;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;

use markhor_theme::{LiveTheme, MotionKind, Rgba};

mod comp;
mod wmcore;

type Conn = markhor_x11::Conn;

/// First-party = WM_CLASS class or instance starts with
/// "markhor" (Settings: class=Settings, instance=markhor-settings).
fn first_party(class: &str, instance: &str) -> bool {
    class.to_lowercase().starts_with("markhor")
        || instance.to_lowercase().starts_with("markhor")
}

#[derive(Clone, Debug)]
struct Client {
    win: Window,
    frame: Window,
    x: i32,
    y: i32, // client position (frame is at y - titlebar)
    w: u32,
    h: u32,
    /// R152 separate pre-maximise/tile and pre-fullscreen
    /// restore rects (see wmcore::RestoreStack).
    restore: wmcore::RestoreStack,
    maximised: bool,
    fullscreen: bool,
    minimised: bool,
    title: String,
    desktop: u32,
    min_w: u32,
    min_h: u32,
    max_w: u32,
    max_h: u32,
    /// v0.0.15 comp-off corner grips [NW, NE, SW, SE]: invisible
    /// override-redirect windows shaped to the rounded corner
    /// triangles OUTSIDE the frame's bounding shape. A press in
    /// an extreme corner triangle can never reach the frame or
    /// the client (X delivers only inside the bounding shape —
    /// the frame's full-rect INPUT shape does not extend past
    /// it, proven with a shape probe), so the v0.0.14 residual
    /// was that those triangles rendered correctly but were not
    /// resize-grabbable. The grips carry background_pixmap=None
    /// and are never painted: the server retains whatever is
    /// beneath them, so they are visually absent. Because that
    /// retained content goes stale when what is beneath changes,
    /// sync_grips unmaps+remaps them on every layout/focus/stack
    /// change, which re-retains the fresh pixels beneath.
    grips: [Window; 4],
    /// WM_CLASS (class, else instance): saved-geometry key.
    class: String,
    /// WM_CLASS instance (first string). Settings sets
    /// instance=markhor-settings, class=Settings, so the
    /// first-party check must look at both (verify 2026-12-23:
    /// Ctrl+Q never grabbed for Settings).
    instance: String,
    /// 2026-12-19 toolkit round: client-side decorations.
    /// _MOTIF_WM_HINTS decorations=none (gedit, GNOME Text
    /// Editor, Firefox, Qt frameless) means the app draws
    /// its own titlebar; the WM frame is then exactly the
    /// client (no titlebar strip, no traffic lights, no
    /// WM corner shape — the app owns its silhouette).
    /// Before this every CSD app showed TWO titlebars.
    csd: bool,
    /// _GTK_FRAME_EXTENTS (left, right, top, bottom): the
    /// shadow margin GTK includes INSIDE its window
    /// geometry. The visible window is the client rect
    /// shrunk by these; maximise/fullscreen/clamp must
    /// offset by them or the headerbar sits inset from
    /// the workarea edge with a shadow gap (2026-12-30
    /// owner (18) GNOME Software framing). Zero for
    /// non-GTK / shadowless CSD.
    gtk_extents: (i32, i32, i32, i32),
    /// Audit 2026-12-20: honoured client state/grouping.
    above: bool,
    transient_for: Option<Window>,
    /// R7: _NET_WM_STATE_MODAL. A modal transient keeps
    /// focus: focusing/clicking its parent redirects here,
    /// and closing it returns focus to the parent. Was not
    /// tracked at all, so a GTK modal file chooser could be
    /// buried under its parent with keys going to the parent.
    modal: bool,
    tiled: Option<String>,
    /// Splash/utility/toolbar/skip-taskbar (2026-12-29
    /// background windows): no focus steal on map, excluded
    /// from _NET_CLIENT_LIST(_STACKING) so Dock/task list
    /// never show it, _NET_WM_STATE_SKIP_TASKBAR preserved.
    /// Still framed/closable; a click focuses it normally.
    background: bool,
    /// r100fix1: tray/indicator-only identity (ibus, KDE
    /// Connect, ayatana...). Background + starts hidden;
    /// close hides instead of WM_DELETE (they ignore it).
    indicator: bool,
    /// R85 _NET_WM_SYNC_REQUEST: XSync counter id (0 =
    /// client does not support sync pacing), last value
    /// sent, when it was sent, and whether a resize
    /// configure is deferred waiting for the client's
    /// paint ack (50 ms timeout, never a wedge).
    /// R151 WM_HINTS input flag + WM_TAKE_FOCUS protocol:
    /// input=False clients must not be force-focused.
    input_hint: bool,
    take_focus: bool,
    sync_counter: u32,
    sync_value: u64,
    sync_sent_at: Option<std::time::Instant>,
    sync_deferred: bool,
}

/// EWMH _NET_WM_STATE action: 0=REMOVE, 1=ADD, 2=TOGGLE.
/// The handler used to read 2 as "off" and everything else
/// as toggle, so GTK4 politely REMOVING fullscreen while
/// mapping put GNOME Text Editor INTO fullscreen, every
/// launch (toolkit audit 2026-12-19, blocker 1).
fn ewmh_state_on(action: u32, cur: bool) -> bool {
    match action {
        0 => false,
        1 => true,
        2 => !cur,
        _ => cur,
    }
}

/// _MOTIF_WM_HINTS decorations=none? Fields: flags,
/// functions, decorations, input_mode, status; flags bit
/// 1 (2) says decorations is meaningful. decorations 0 =
/// none; 1 = all (with the other bits naming exceptions,
/// which we deliberately do not half-honour).
fn motif_no_decorations(vals: &[u32]) -> bool {
    vals.len() >= 3 && vals[0] & 2 != 0 && vals[2] == 0
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Zone {
    Titlebar,
    N,
    S,
    E,
    W,
    NE,
    NW,
    SE,
    SW,
    Client,
}

enum Drag {
    None,
    Move {
        win: Window,
        dx: i32,
        dy: i32,
        was_max: bool,
        start_x: i32,
    },
    Resize {
        win: Window,
        zone: Zone,
        sx: i32,
        sy: i32,
        geo: (i32, i32, u32, u32),
    },
}

/// v0.0.36 drag/resize pacing for the reduced (remote)
/// profile: `handle_motion` applies at most once per
/// remote-frame interval, coalescing to the latest position.
/// The pending position is never lost — the event loop wakes
/// every 8 ms and applies it when due, and button release
/// always applies the final position. Full profile: every
/// motion applies immediately, exactly as before.
#[derive(Default)]
struct MotionPacer {
    last_applied: Option<std::time::Instant>,
    pending: Option<(i32, i32)>,
    interval_ms: u64,
}

impl MotionPacer {
    /// Offer a (coalesced) motion position. Returns the
    /// position to apply now, or None if it was parked as
    /// pending until the interval elapses.
    fn offer(
        &mut self,
        pos: (i32, i32),
        now: std::time::Instant,
        reduced: bool,
        interval_ms: u64,
    ) -> Option<(i32, i32)> {
        if !reduced {
            self.pending = None;
            self.last_applied = Some(now);
            return Some(pos);
        }
        self.interval_ms = interval_ms.max(1);
        match self.last_applied {
            Some(t)
                if now.saturating_duration_since(t)
                    < std::time::Duration::from_millis(self.interval_ms) =>
            {
                self.pending = Some(pos);
                None
            }
            _ => {
                self.pending = None;
                self.last_applied = Some(now);
                Some(pos)
            }
        }
    }

    /// The pending position, once the interval has elapsed
    /// since the last applied motion.
    fn take_due(&mut self, now: std::time::Instant) -> Option<(i32, i32)> {
        let pos = self.pending?;
        let due = match self.last_applied {
            Some(t) => {
                now.saturating_duration_since(t)
                    >= std::time::Duration::from_millis(self.interval_ms.max(1))
            }
            None => true,
        };
        if due {
            self.pending = None;
            self.last_applied = Some(now);
            Some(pos)
        } else {
            None
        }
    }

    /// Button release: if a position is pending, the release
    /// position is the final one and must be applied. Resets
    /// pacing so the next drag's first motion is immediate.
    fn take_final(&mut self, release_pos: (i32, i32)) -> Option<(i32, i32)> {
        let had_pending = self.pending.take().is_some();
        self.last_applied = None;
        if had_pending {
            Some(release_pos)
        } else {
            None
        }
    }

    fn reset(&mut self) {
        self.pending = None;
        self.last_applied = None;
    }
}

/// Pure pre-map adoption match: root property values
/// [backend_pid, player_window] claim `win` only when its
/// _NET_WM_PID is exactly the backend pid, the pid is
/// nonzero, and the window is not the player itself.
fn adopt_match(vals: &[u32], win_pid: u32, win: Window) -> bool {
    vals.len() >= 2 && vals[0] != 0 && win_pid == vals[0] && win != vals[1]
}

struct Wm {
    conn: Conn,
    screen: usize,
    root: Window,
    atoms: markhor_x11::Atoms,
    /// ARGB visual/colormap for frame windows (item L: frames
    /// must be depth-32 or their rounded corners have no alpha
    /// channel and render BLACK).
    visual: Visualid,
    colormap: Colormap,
    clients: HashMap<Window, Client>,
    /// v0.0.41: retained scene per framed client (titlebar
    /// background / traffic cluster / title / perimeter
    /// strips), keyed by client window.
    frame_scenes: HashMap<Window, markhor_render::scene::Scene>,
    /// When each frame last got a forced present (v0.0.41):
    /// ConfigureNotify forces only inside the map/resize burst
    /// window; a later stacking-only configure (focus raise)
    /// must not re-present the whole frame.
    frame_forced_at: HashMap<Window, std::time::Instant>,
    /// Last frame size presented per client (v0.0.58): a
    /// forced present only needs the visible strips plus any
    /// newly exposed area (growth) — the retained interior
    /// already holds transparent pixels from the first
    /// whole-frame present. See draw_frame_inner.
    frame_last_size: HashMap<Window, (i32, i32)>,
    /// v0.0.131: frame title geometries already logged
    /// (FRAME_TITLE, once per distinct geometry).
    frame_title_log: HashSet<String>,
    /// R124: cached frame-title text width per window
    /// (title + theme generation). draw_frame_inner runs
    /// per resize-drag step and was allocating a cairo
    /// surface + Pango measure every call for a title
    /// that had not changed.
    frame_title_w: HashMap<Window, (String, u64, i32)>,
    frame_of: HashMap<Window, Window>,
    /// r300fix batch3: cached panel/dock window ids for
    /// Mission Control restacking (was: query_tree + a
    /// WM_NAME round-trip per root child on every open,
    /// on the WM UI thread).
    shell_wins: Vec<Window>,
    /// r300fix2 (item 9): clients whose BOUNDING shape is a
    /// silhouette (desktop pet in a transparent canvas) —
    /// excluded from the rectangular frame shadow and the
    /// rounded-corner masks. Rechecked on a throttle because
    /// the pet applies its shape just after mapping.
    shaped_clients: HashSet<Window>,
    shaped_checked_at: Option<std::time::Instant>,
    shaped_attempts: HashMap<Window, u8>,
    /// Snapshot cache per minimised window, for the
    /// restore warp (the window is unmapped then).
    anim_snaps: HashMap<Window, cairo::ImageSurface>,
    /// Corner grip window -> (client window, corner zone).
    grip_of: HashMap<Window, (Window, Zone)>,
    stacking: Vec<Window>, // client windows, bottom..top
    active: Option<Window>,
    drag: Drag,
    theme: LiveTheme,
    cursors: markhor_x11::CursorTheme,
    /// Item P4: the cursor theme the cache was built from —
    /// reloaded live when Settings changes it.
    cursor_theme_name: String,
    /// S14-140/171: cursor size last re-dressed live. The old
    /// trigger compared the theme name only, so a size-only
    /// change never reached root/frames/apps.
    cursor_size_applied: i32,
    last_click: (u64, i32, i32),
    ignore_unmap: HashSet<Window>,
    /// Windows held unmapped for Player pre-map adoption:
    /// (window, player window, held since). See adopt_hold.
    adopt_held: Vec<(Window, Window, std::time::Instant)>,
    /// Held windows being released to normal framing; the
    /// next frame_client call must not re-hold them.
    adopt_release: HashSet<Window>,
    /// Last (window, cursor name) applied for hover zones, so motion
    /// events only touch the server when the zone actually changes.
    hover_cursor: Option<(Window, &'static str)>,
    /// v0.0.19: client window whose traffic-light cluster the
    /// pointer is over (any of close/min/max) — draw_frame shows
    /// the × / − / + glyphs on all three while set, plain dots
    /// otherwise (macOS behaviour).
    traffic_hover: Option<Window>,
    /// Mac-resemblance batch 3: Stage Manager grouping.
    /// When on, focusing a window minimises other apps'
    /// windows on that desktop (recorded in stage_hidden so
    /// they restore when their app takes the stage or the
    /// mode is switched off). Persisted in wm.toml.
    stage_manager: bool,
    stage_hidden: Vec<Window>,
    /// One event peeked while deciding whether to paint (see the
    /// paint block): painting is deferred while events are queued.
    pending_event: Option<Event>,
    /// Last screen size the layout was reconciled against; the loop
    /// watches the LIVE size (RANDR resizes — xrandr, xorgxrdp
    /// client resizes) and re-lays-out when it changes (v0.0.9).
    last_size: (u16, u16),
    comp: Option<comp::Compositor>,
    desktops: u32,
    current_desktop: u32,
    mc: Option<McState>,
    icons: markhor_render::IconCache,
    wallpaper_pixmap: Option<Pixmap>,
    wallpaper_picture: Option<render::Picture>,
    wallpaper_key: Option<String>,
    wallpaper_size: (u16, u16),
    anim: Option<Anim>,
    /// v0.1.4 stage 2: Places slide + wallpaper crossfade
    /// (comp-on) state; the wallpaper raster is kept so a
    /// change can blend old -> new.
    switch_anim: Option<SwitchAnim>,
    wallpaper_surface: Option<cairo::ImageSurface>,
    wp_fade: Option<(markhor_appkit::Entrance, cairo::ImageSurface)>,
    /// Settle window (compositor_settle_ms token): on Xvfb a
    /// window's backing pixmap is only finalised some time
    /// after the map/draw burst, and a picture named before
    /// that composites stale content (this hid Mission
    /// Control and, earlier, frame titlebars). v0.0.151: while
    /// the window is open the settle repaints only the
    /// affected windows' shadow-grown boxes (settle_windows),
    /// paced; ONE full paint runs when it expires — motion
    /// stopped for the whole window (debounce). The old form
    /// forced FULL repaints every loop iteration and every
    /// ConfigureNotify re-armed it, so a drag was back-to-back
    /// full-screen erase-then-paint: the movement strobe.
    settle_until: Option<std::time::Instant>,
    settle_windows: Vec<Window>,
    /// v0.0.151 compositor paint pacing: last paint instant.
    /// Paints coalesce to the frame-interval token (frame_fps
    /// full profile, remote_frame_fps reduced); damage that
    /// arrives inside the interval stays dirty and paints on
    /// the next due wake, never dropped.
    last_comp_paint: Option<std::time::Instant>,
    /// Hot corners (v0.0.9): which corner zone the pointer is
    /// currently inside (edge-trigger state) + poll cadence, and
    /// the windows minimised by a show-desktop trigger.
    corner_armed: Option<usize>,
    corner_poll: std::time::Instant,
    show_desktop_set: Vec<Window>,
    /// Item I1: the shared context menu, used for the desktop
    /// (root window) right-click menu.
    menu: markhor_appkit::ContextMenu,
    /// Global shortcuts (item N8): resolved (action, mods,
    /// keysym, keycode) grabs from keybindings.toml, the raw
    /// (keycode, mods) pairs currently grabbed (for ungrabbing
    /// on reload), the server keymap used to resolve keysyms,
    /// and the bindings file's mtime for live-reload polling.
    kb_grabs: Vec<(String, u16, u32, u8)>,
    kb_grabbed: Vec<(u8, u16)>,
    kb_keymap: std::collections::HashMap<u8, Vec<u32>>,
    kb_mtime: Option<std::time::SystemTime>,
    kb_poll: std::time::Instant,
    /// True while Settings is capturing a rebind: all shortcut
    /// grabs are dropped so the chord reaches the Settings
    /// window (a passive root grab would swallow it first).
    kb_suspended: bool,
    /// v0.0.28 perf: animation/MC frame pacing + idle poll
    /// throttles (theme stat + screen-size check were per-loop).
    last_anim_tick: std::time::Instant,
    /// v0.0.36 reduced-profile drag/resize motion pacing.
    drag_pacer: MotionPacer,
    last_mc_draw: std::time::Instant,
    theme_poll_at: std::time::Instant,
    size_poll_at: std::time::Instant,
    dock_cfg_fingerprint: DockCfgFingerprint,
    /// v0.0.32 desktop drop target: XDND atoms (the root
    /// window advertises XdndAware), the live hover/pending
    /// drop state, and the highlight window shown while a
    /// file drag hovers the desktop background.
    xdnd: markhor_appkit::xdnd::Atoms,
    desktop_hover: Option<DesktopHover>,
    desktop_pending: Option<DesktopPending>,
    desktop_highlight: Option<Window>,
    desktop_highlight_action: Option<markhor_appkit::xdnd::Action>,
    /// The desktop drop window itself (0 until created after
    /// the compositor decision). A real WM-owned window is
    /// required: XDND ClientMessages are sent with
    /// NoEventMask, which X delivers to the window's CREATOR
    /// — for the root window that is the server, so a
    /// root-window target never receives Enter/Position/Drop
    /// (proven in the v0.0.32 proof's first run).
    desktop_win: Window,
    /// Adaptive frame governor (measured paint time).
    governor: wmcore::Governor,
    /// Frame size to draw instead of the stored geometry
    /// (the current animation step), so the titlebar, title
    /// and perimeter follow the window instead of sitting at
    /// the final size while the frame is halfway there.
    frame_draw_size: Option<(Window, u32, u32)>,
    switcher: Option<Switcher>,
    /// R265 drag-to-edge tiling preview overlay.
    tile_preview: Option<(Window, &'static str)>,
    /// R270 volume/brightness OSD overlay + shown-at.
    osd: Option<(Window, std::time::Instant)>,
    /// Real modifier masks from the server's modifier map:
    /// (alt, super, numlock). Hard-coding Mod1/Mod4/Mod2 is
    /// how shortcuts silently die on a guest whose keymap
    /// puts Alt/Super elsewhere.
    mod_masks: (u16, u16, u16),
    /// Saved per-app geometry, loaded once, written on change.
    saved_geo: std::collections::HashMap<String, (i32, i32, u32, u32)>,
    /// 1 s TTL caches: workarea() re-read+parsed dock.toml on
    /// EVERY call and corner_actions corners.toml every
    /// 150 ms — idle file I/O on a 2-core guest for nothing.
    dock_reserve_cache: std::cell::RefCell<Option<(std::time::Instant, (i32, i32, i32, i32))>>,
    last_workarea: (i32, i32, u32, u32),
    corner_cache: std::cell::RefCell<Option<(std::time::Instant, [String; 4])>>,
    desktop_icons: Vec<(i32, i32, i32, i32, std::path::PathBuf)>,
    desktop_icon_sel: Option<std::path::PathBuf>,
    desktop_icons_stamp: String,
    desktop_drag: Option<(std::path::PathBuf, i32, i32, bool)>,
    /// R7: live desktop-icon drag position; persisted once
    /// on release instead of a file write per motion event.
    desktop_drag_pos: Option<(i32, i32)>,
    confirm_logout: Option<Window>,
    /// Close sent WM_DELETE at this instant; if the client
    /// is still mapped 700 ms later it refused (save
    /// prompt) and its geometry is restored. Round-4 hung
    /// handling rides on the same record (see PendingClose).
    pending_close: Option<PendingClose>,
    /// When each client's close was last refused (still
    /// mapped after WM_DELETE): a second close attempt
    /// within 20 s offers Force Quit (no-ping clients).
    close_refused: std::collections::HashMap<Window, std::time::Instant>,
    /// "X is not responding" dialog: (dialog window,
    /// target client, display name).
    force_quit_dialog: Option<(Window, Window, String)>,
    /// Compositor paints since start (sync-roundtrip pacing).
    paint_count: u64,
}

/// One in-flight close request (round-4 hung-client
/// handling). `ping` = client advertised _NET_WM_PING and
/// we sent one with the WM_DELETE; `pong` = it answered
/// (alive: a refusal is a save prompt, not a hang);
/// `restored` = the 700 ms geometry restore already ran.
#[derive(Clone, Copy)]
struct PendingClose {
    win: Window,
    at: std::time::Instant,
    ping: bool,
    pong: bool,
    restored: bool,
}

/// An XDND drag hovering the desktop background (v0.0.32).
struct DesktopHover {
    source: Window,
    version: u32,
    types: Vec<Atom>,
    action: markhor_appkit::xdnd::Action,
    accept: bool,
}

/// A desktop drop whose XdndSelection conversion is in flight.
struct DesktopPending {
    source: Window,
    version: u32,
    action: markhor_appkit::xdnd::Action,
    chosen: Atom,
    deadline: std::time::Instant,
    /// v0.0.35 INCR receiver for large payloads.
    incr: Option<markhor_appkit::xdnd::IncrReceiver>,
    prop: Atom,
}

/// A running minimise/restore geometry animation (v0.0.7; v0.0.19
/// split Motion tokens: duration = MotionKind::Minimise via
/// Metrics::motion_ms, instant under Reduce Motion). Driven from
/// the event loop by tick_anim().
struct Anim {
    win: Window,
    from: (i32, i32, u32, u32), // frame rect
    to: (i32, i32, u32, u32),   // frame rect
    start: std::time::Instant,
    dur_ms: u64,
    minimise: bool,
    /// Magic Lamp approximation (v0.0.10): per-component easing — the
    /// width funnels on a smoothstep while the height squash is
    /// delayed, bottom-anchored, so the window reads as pouring
    /// into the Dock. A true genie bend is non-affine and cannot
    /// be done with real window geometry (this WM animates real
    /// frames, not textures); this is the closest rect model.
    genie: bool,
    /// v0.1.4 stage 2: "minimise" | "restore" | "open" |
    /// "maximise" | "fullscreen" (WM_ANIM proof line) and
    /// the frames actually presented.
    kind: &'static str,
    frames: u32,
    /// 2026-12-19: client size held for the WHOLE animation
    /// (the larger of the two ends; the frame clips it). The
    /// old code resized the client on every step, so the app
    /// did a full Cairo reflow+repaint per frame — on the
    /// owner's 2-core QEMU guest that was the animation:
    /// 5 presented steps in 240 ms, each one stale by the
    /// time it landed. One resize at the start, one at the
    /// settled layout, none in between.
    client: (u32, u32),
    /// r300fix batch3 (owner: animations none work as
    /// preview shows): minimise/restore/open/close run as
    /// a SNAPSHOT warp — the frame's pixels captured once,
    /// painted scaled (scale), translated whole (slide) or
    /// strip-warped (genie) into an override overlay while
    /// the real frame is unmapped. The old rect animation
    /// froze the client inside a shrinking frame: content
    /// was CROPPED, so no effect matched its preview.
    /// None = geometry animation (maximise/fullscreen,
    /// where reflow is the honest motion, or capture
    /// failed and we fall back).
    snap: Option<SnapAnim>,
}

struct SnapAnim {
    overlay: Window,
    image: cairo::ImageSurface,
    /// "scale" | "slide" | "genie"
    effect: &'static str,
    edge: String,
    /// Full-size frame rect the snapshot was taken at.
    full: (i32, i32, u32, u32),
}

/// Alt/Super+Tab window switcher (2026-12-19: it simply did
/// not exist — no binding, no overlay, so the owner's
/// shortcut did nothing). MRU order, keyboard grabbed while
/// open, modifier release commits, Esc cancels.
struct Switcher {
    win: Window,
    wins: Vec<Window>,
    sel: usize,
    /// Canonical modifier that opened it (MOD_ALT/MOD_SUPER);
    /// releasing it commits.
    modifier: u16,
    rect: (i32, i32, i32, i32),
    /// R11: (cell_w, cell_h), shrunk to fit at high counts.
    cell: (i32, i32),
}

/// v0.1.4 stage 2 Places slide: incoming/outgoing frames
/// (window, frame, resting x) move horizontally as one
/// desktop; move-only, so no client reflow and clean
/// compositor-off. Stored client geometry never changes.
struct SwitchAnim {
    start: std::time::Instant,
    dur_ms: u64,
    dir: i32,
    dist: f64,
    frames: u32,
    incoming: Vec<(Window, Window, i32)>,
    outgoing: Vec<(Window, Window, i32)>,
}

struct McState {
    win: Window,
    tiles: Vec<(i32, i32, i32, i32, Window)>,
    pills: Vec<(i32, i32, i32, i32, u32)>, // x, y, w, h, desktop
    /// Blurred snapshot of the desktop taken just before MC opened
    /// (v0.0.7): the frosted backdrop, dimmed by mc_dim_alpha.
    bg: Option<cairo::ImageSurface>,
    /// Live window thumbnails cropped from the SAME unblurred
    /// snapshot (frame rectangles), keyed by client window.
    thumbs: std::collections::HashMap<Window, cairo::ImageSurface>,
    /// Item N6 completion: the tile / Space pill currently
    /// hovered (drives the × badges), the "+" add-Space pill
    /// rect, a pending tile press (click vs drag disambiguation:
    /// window, start x/y, grab offset x/y), an active thumbnail
    /// drag (window, grab offset x/y, current x/y), and the
    /// windows closed from inside MC (optimistically dismissed
    /// from the grid before their DestroyNotify lands).
    hover_tile: Option<Window>,
    hover_pill: Option<u32>,
    add_pill: Option<(i32, i32, i32, i32)>,
    press: Option<(Window, i32, i32, i32, i32)>,
    drag: Option<(Window, i32, i32, i32, i32)>,
    closed: std::collections::HashSet<Window>,
    /// v0.0.19 entrance (MissionDeck duration token).
    entrance: markhor_appkit::Entrance,
    /// v0.0.41: retained MC scene (backdrop / per-tile /
    /// per-pill / hover-badge / drag nodes). Entrance frames
    /// present via changed-block diff; settled hover/drag
    /// repaints only the affected nodes (v0.0.29's block-diff
    /// present is subsumed by the scene entrance path).
    scene: markhor_render::scene::Scene,
    prev_alpha: f64,
    exposes: u32,
    /// Batch 5 App Exposé: when set, only windows of this
    /// app class (lowercase) tile in the Deck.
    filter_class: Option<String>,
    /// Keyboard-selected tile (arrows/Tab, Enter activates,
    /// Delete closes) and live-thumbnail refresh generation.
    sel: Option<Window>,
    thumb_gen: u64,
    thumbs_at: std::time::Instant,
}

/// Rectangles approximating a rounded rect, for X Shape
/// bounding regions (item L). `top`/`bottom` select which corner
/// pairs are rounded; rows with equal insets are merged.
fn rounded_rects(w: i32, h: i32, r: i32, top: bool, bottom: bool) -> Vec<Rectangle> {
    if w <= 0 || h <= 0 {
        return Vec::new();
    }
    let r = r.max(0).min(w / 2).min(h / 2);
    if r == 0 {
        return vec![Rectangle { x: 0, y: 0, width: w as u16, height: h as u16 }];
    }
    let inset = |dy: i32| -> i32 {
        // dy = distance from the corner's edge row (0..r).
        let d = (r - dy) as f64;
        let v = r as f64 - (r as f64 * r as f64 - d * d).max(0.0).sqrt();
        v.ceil() as i32
    };
    let mut out: Vec<Rectangle> = Vec::new();
    let mut y = 0;
    while y < h {
        let mut l = 0;
        let mut rr = 0;
        if top && y < r {
            l = l.max(inset(y));
            rr = rr.max(inset(y));
        }
        if bottom && y >= h - r {
            let dy = y - (h - r);
            l = l.max(inset(r - 1 - dy));
            rr = rr.max(inset(r - 1 - dy));
        }
        // Merge following rows with identical insets.
        let mut y2 = y + 1;
        while y2 < h {
            let (mut l2, mut r2) = (0, 0);
            if top && y2 < r {
                l2 = l2.max(inset(y2));
                r2 = r2.max(inset(y2));
            }
            if bottom && y2 >= h - r {
                let dy = y2 - (h - r);
                l2 = l2.max(inset(r - 1 - dy));
                r2 = r2.max(inset(r - 1 - dy));
            }
            if (l2, r2) != (l, rr) {
                break;
            }
            y2 += 1;
        }
        out.push(Rectangle {
            x: l as i16,
            y: y as i16,
            width: (w - l - rr).max(1) as u16,
            height: (y2 - y) as u16,
        });
        y = y2;
    }
    out
}

/// User-visible name of Place `d` (0-based). Markhor calls
/// them Places everywhere — Mission Deck pills used to say
/// "Space 1..4" and _NET_DESKTOP_NAMES agreed with the wrong
/// name (2026-12-19 audit).
fn place_name(d: u32) -> String {
    format!("Place {}", d + 1)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// v0.0.131 frame title bound. Audit: the title node
/// was centred and clamped only to the frame width,
/// with no inset for the traffic-light cluster, so a
/// long title ellipsised across the full titlebar and
/// its ink ran under the traffic lights (visible in
/// the v0.0.130 About screenshots, taken at
/// font_size 17: the 44-char title measures
/// text_w=505 in the 480-wide frame, so it inked
/// from x=0, under the cluster whose lights end at
/// traffic_margin + 3*traffic_diameter +
/// 2*traffic_gap = 64; even at the default text
/// size it measures 332, wider than the 328 between
/// the insets). Now the
/// node is clamped to the width between symmetric
/// cluster insets (cluster_w = lights + spacing_md
/// gap = 76 by default), so an over-long title
/// ellipsises inside [cluster_w, w - cluster_w] and
/// stays centred; a title that fits between the
/// insets inks exactly where it did before (centred
/// in the frame either way). Returns (title_x,
/// title_w).
/// Saved per-app window geometry
/// (~/.config/markhor/window-geometry.json, keyed by
/// WM_CLASS): size+position restored on relaunch, clamped
/// to the screen the user has NOW (wmcore::clamp_rect).
fn saved_geo_path() -> std::path::PathBuf {
    markhor_core::config_file("window-geometry.json")
}
fn load_saved_geo() -> std::collections::HashMap<String, (i32, i32, u32, u32)> {
    let mut out = std::collections::HashMap::new();
    if let Ok(text) = std::fs::read_to_string(saved_geo_path()) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(map) = v.as_object() {
                for (k, r) in map {
                    let a: Vec<i64> = r.as_array().map(|a| a.iter().filter_map(|x| x.as_i64()).collect()).unwrap_or_default();
                    if a.len() == 4 && a[2] > 0 && a[3] > 0 {
                        out.insert(k.clone(), (a[0] as i32, a[1] as i32, a[2] as u32, a[3] as u32));
                    }
                }
            }
        }
    }
    out
}

fn frame_title_geometry(
    w: i32,
    text_w: i32,
    cluster_w: i32,
    spacing_md: i32,
) -> (i32, i32) {
    let avail = (w - 2 * cluster_w.max(0)).max(1);
    let title_w = (text_w + 2 * spacing_md).clamp(1, avail);
    ((w - title_w) / 2, title_w)
}

/// Dock-band reserve for the work area. v0.0.246 (owner
/// Mehtab, 2026-12-17: "the issue with dock not acting as
/// overlaying area if auto hide is off instead of taking
/// full area"): the DEFAULT is now a floating OVERLAY —
/// the Dock reserves NOTHING in either auto-hide mode, so
/// _NET_WORKAREA, maximise, tiling and placement all use
/// the full area below the menu bar and the Dock card
/// floats above the windows (supersedes the v0.0.153/
/// v0.0.211/v0.0.225 reserved-band default). Only an
/// explicit dock.toml `reserve_space = true` (Settings
/// Desktop & Dock -> "Reserve space for Dock", default
/// off; existing configs without the key get overlay)
/// brings back the v0.0.153 band: dock height (icon +
/// 2*dock_padding + dot row, mirroring markhor-dock) +
/// dock_bottom_margin + spacing_md breathing room, the
/// user's icon_size override clamped to the dock min/max
/// tokens. An explicit reserve wins over auto-hide too:
/// the user asked for the band, so the toggle always has
/// a visible effect instead of silently no-opping.
fn dock_band_reserve(m: &markhor_theme::Metrics, cfg: &serde_json::Value) -> i32 {
    if !cfg.get("reserve_space").and_then(|b| b.as_bool()).unwrap_or(false) {
        return 0;
    }
    let icon = cfg
        .get("icon_size")
        .and_then(|i| i.as_i64())
        .map(|i| i as i32)
        .unwrap_or(m.dock_icon_size)
        .clamp(m.dock_min_icon, m.dock_max_icon);
    let base = icon + 2 * m.dock_padding + m.dock_dot_row_height
        + m.dock_bottom_margin + m.spacing_md;
    // v0.0.225 (owner: Dock taking area, magnification on):
    // a magnified icon grows UP from its resting bottom and
    // protrudes above the card by ceil(icon*mag) - resting_top
    // (resting_top = dock_padding + 1 + dot_row/5 bias, the
    // markhor-dock dock_icon_top comp-off geometry; icon 54, mag
    // 0.5: 27 - 11 = 16 px). The spacing_md gap alone (12)
    // left the protruding icon overlapping a maximised
    // window's bottom by ~4-6 px and eating its clicks.
    // Bound it: reserve the excess so the maximised bottom
    // sits at or above the magnified icon top — zero overlap.
    // Overlay default reserves 0 above (v0.0.246).
    if cfg.get("magnification").and_then(|b| b.as_bool()).unwrap_or(false) {
        let resting_top = m.dock_padding + 1 + (m.dock_dot_row_height.max(0) / 5).min(4);
        let protrusion = ((icon as f64 * m.dock_magnification).ceil() as i32 - resting_top).max(0);
        base + (protrusion - m.spacing_md).max(0)
    } else {
        base
    }
}

/// v0.0.225: dock.toml change fingerprint (mtime, len,
/// content hash). The old poll compared mtime only behind
/// an is_some() guard, so the toggle that CREATED dock.toml
/// (None -> Some) never relayout maximised windows, and two
/// writes inside one filesystem timestamp tick were
/// invisible. None = file absent; any transition counts.
type DockCfgFingerprint = Option<(std::time::SystemTime, u64, u64)>;
fn dock_cfg_fingerprint(path: &std::path::Path) -> DockCfgFingerprint {
    use std::hash::{Hash, Hasher};
    let md = std::fs::metadata(path).ok()?;
    let mtime = md.modified().ok()?;
    let bytes = std::fs::read(path).unwrap_or_default();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    Some((mtime, md.len(), h.finish()))
}

/// Audit 2026-12-20 S3-005: choose cols/tile size so ALL tiles
/// fit the given box (tiles shrink, never clip). Returns
/// (cols, tile_w, tile_h, gap). Label height is caller-owned.
fn deck_grid(n: i32, avail_w: i32, avail_h: i32, label_h: i32) -> (i32, i32, i32, i32) {
    let n = n.max(1); let gap = 20;
    let mut best = (1, 0, 0);
    for cols in 1..=n.min(8) {
        let rows = (n + cols - 1) / cols;
        let w_by_w = (avail_w - (cols - 1) * gap) / cols;
        let h_cell = (avail_h - (rows - 1) * gap) / rows - label_h;
        let w = w_by_w.min(h_cell * 3 / 2).min(300);
        if w >= best.1 { best = (cols, w, (w * 2 / 3).max(40)); }
    }
    (best.0, best.1.max(60), best.2.max(40), gap)
}
/// r300fix2 batch B Mission Control app-icon badge
/// (pure): small macOS-style icon overlapping the
/// thumbnail's bottom-left corner. Tiles had NO app
/// icon over live thumbnails, and the no-thumbnail
/// fallback icon ran to 64 px (oversized/generic
/// read). Badge is ~28 px on a full 300 px tile,
/// never above 32, and stays inside the tile width.
fn mc_badge_geom(dx: f64, dy: f64, dw: f64, dh: f64) -> (f64, f64, f64) {
    let size = (dw * 0.13).clamp(24.0, 36.0);
    let x = dx + 5.0;
    // Sit on the thumbnail's bottom edge, overlapping
    // it by most of the badge (label sits below).
    let y = dy + dh - size + 4.0;
    (x, y, size)
}

/// Icon lookup key for a Mission Control tile (pure):
/// first-party apps carry the real id in the INSTANCE
/// (Settings: class "Settings", instance
/// "markhor-settings") — keying on class alone gave
/// generic/wrong icons. Otherwise class wins
/// (instance can be a role like "Navigator").
fn mc_icon_key<'a>(class: &'a str, instance: &'a str) -> &'a str {
    let inst = instance.trim();
    if inst.to_lowercase().starts_with("markhor") {
        return inst;
    }
    if !class.trim().is_empty() {
        return class;
    }
    inst
}

/// Titlebar grows with text size (S0-010): exact base at 11pt.
fn titlebar_for_font(base: i32, font: f64) -> i32 { base.max((font * 1.6).ceil() as i32 + 8) }
/// Deck pill geometry grows with text (S3-016).
fn pill_for_font(font: f64) -> (i32, i32) {
    (((92.0 * font / 11.0).ceil() as i32).max(92), ((font * 1.8).ceil() as i32 + 8).max(30))
}

/// Mission Control Space thumbnail cards (macOS strip):
/// card = miniature desktop (wallpaper tint + window
/// rects at true relative geometry) over a label row.
/// Cards shrink to fit many Places on a narrow screen;
/// never wider than the screen, add-card included.
fn mc_space_card(desktops: i32, screen_w: i32) -> (i32, i32) {
    let avail = (screen_w - 48).max(120);
    // n cards + add card (44) + 10px gaps.
    let w = ((avail - 44 - 10 * desktops.max(1)) / desktops.max(1)).clamp(56, 148);
    let thumb_h = (w * 9 / 16).clamp(32, 84);
    (w, thumb_h + 22)
}

/// Spatial keyboard step among tile centres: nearest tile
/// in the pressed direction (pure, unit-tested).
fn mc_spatial_step(tiles: &[(i32, i32, i32, i32, u32)], cur: u32, dx: i32, dy: i32) -> Option<u32> {
    let (cx, cy) = tiles.iter().find(|t| t.4 == cur)
        .map(|t| (t.0 + t.2 / 2, t.1 + t.3 / 2))?;
    let mut best: Option<(i64, u32)> = None;
    for t in tiles {
        if t.4 == cur { continue; }
        let (tx, ty) = (t.0 + t.2 / 2, t.1 + t.3 / 2);
        let (vx, vy) = (tx - cx, ty - cy);
        let along = vx * dx + vy * dy;
        if along <= 0 { continue; }
        let across = (vx * dy - vy * dx).abs() as i64;
        let score = along as i64 * 2 + across * 3;
        if best.map(|(b, _)| score < b).unwrap_or(true) {
            best = Some((score, t.4));
        }
    }
    best.map(|(_, w)| w)
}
fn wm_cfg() -> serde_json::Value { markhor_core::read_toml_json(&markhor_core::config_file("wm.toml")) }
fn wm_cfg_set(key: &str, val: serde_json::Value) {
    let mut v = wm_cfg();
    if !v.is_object() { v = serde_json::json!({}); }
    v[key] = val;
    let _ = markhor_core::write_toml_json(&markhor_core::config_file("wm.toml"), &v);
}
fn persisted_desktops() -> u32 {
    wm_cfg().get("places_count").and_then(|v| v.as_u64()).map(|n| (n as u32).clamp(1, 16)).unwrap_or(4)
}

impl Wm {
    fn titlebar(&self) -> i32 {
        titlebar_for_font(self.theme.metrics.titlebar_height, self.theme.metrics.font_size)
    }

    /// Titlebar strip for ONE client: 0 for CSD windows
    /// (the app's own headerbar is the only titlebar).
    fn tb_for(&self, c: &Client) -> i32 {
        if c.csd || c.fullscreen { 0 } else { self.titlebar() } // S2-010: fullscreen has NO strip
    }

    /// _MOTIF_WM_HINTS decorations=none on a (possibly
    /// unmapped) window.
    fn window_csd(&self, win: Window) -> bool {
        self.conn.get_property(false, win, self.atoms.motif_wm_hints,
                self.atoms.motif_wm_hints, 0, 5).ok()
            .and_then(|c| c.reply().ok())
            .and_then(|r| r.value32().map(|v| v.collect::<Vec<u32>>()))
            .map(|v| motif_no_decorations(&v))
            .unwrap_or(false)
    }

    /// _GTK_FRAME_EXTENTS of a CSD window, clamped sane
    /// (a bogus huge margin must not push the window
    /// off-screen at maximise).
    fn window_gtk_extents(&self, win: Window) -> (i32, i32, i32, i32) {
        let atom = self.conn.intern_atom(true, b"_GTK_FRAME_EXTENTS")
            .ok().and_then(|c| c.reply().ok()).map(|r| r.atom)
            .filter(|a| *a != 0);
        let Some(atom) = atom else { return (0, 0, 0, 0) };
        let vals = markhor_x11::get_cardinals(&self.conn, win, atom);
        if vals.len() < 4 {
            return (0, 0, 0, 0);
        }
        let c = |v: u32| (v as i32).clamp(0, 128);
        (c(vals[0]), c(vals[1]), c(vals[2]), c(vals[3]))
    }

    /// Effective frame interval: theme token, slowed to what
    /// this machine can actually paint (wmcore::Governor).
    fn frame_interval(&self) -> u64 {
        self.governor.interval_ms(self.theme.metrics.frame_interval_ms(self.reduced()))
    }

    /// Hints + max box for one client (wmcore::clamp_size).
    fn clamp_for(&self, c: &Client, w: i64, h: i64) -> (u32, u32) {
        let (_, _, waw, wah) = self.workarea_for_client(c);
        wmcore::clamp_size(w, h, c.min_w, c.min_h, c.max_w, c.max_h, waw,
            wah.saturating_sub(self.tb_for(c).max(0) as u32).max(1))
    }

    /// Maximised client rect: the work area, never beyond it,
    /// and never beyond the client's own maximum hint (a
    /// fixed-max app centres in the work area instead of
    /// being stretched past the size it can draw).
    fn maximised_rect(&self, c: &Client) -> (i32, i32, u32, u32) {
        // R28: the client's own monitor, not the whole
        // multi-monitor screen.
        let (x, y, w, h) = self.workarea_for_client(c);
        let tb = self.tb_for(c);
        // CSD shadow margin lives inside the client rect:
        // grow the client by the extents and offset it so
        // the VISIBLE window (headerbar included) exactly
        // fills the workarea — no shadow gap at the top,
        // controls unstretched at their natural size.
        let (el, er, et, eb) = if c.csd { c.gtk_extents } else { (0, 0, 0, 0) };
        let want_w = w as i64 + (el + er) as i64;
        let want_h = h.saturating_sub(tb.max(0) as u32) as i64 + (et + eb) as i64;
        let (cw, ch) = self.clamp_for(c, want_w, want_h);
        let vx = x + (w as i32 - (cw as i32 - el - er)) / 2;
        let vy = y + tb + (h as i32 - tb - (ch as i32 - et - eb)) / 2;
        (vx - el, vy - et, cw, ch)
    }

    /// Persist a normal window's geometry per app class
    /// (change-gated; maximised/fullscreen/minimised and
    /// mid-animation rects are never the saved size).
    fn save_geo(&mut self, c: &Client) {
        if c.class.is_empty() || c.maximised || c.fullscreen || c.minimised || c.tiled.is_some()
            || self.anim.as_ref().map(|a| a.win) == Some(c.win) {
            return;
        }
        let r = (c.x, c.y, c.w, c.h);
        if self.saved_geo.get(&c.class) == Some(&r) {
            return;
        }
        self.saved_geo.insert(c.class.clone(), r);
        let map: serde_json::Map<String, serde_json::Value> = self.saved_geo.iter()
            .map(|(k, r)| (k.clone(), serde_json::json!([r.0, r.1, r.2, r.3]))).collect();
        let path = saved_geo_path();
        if let Some(d) = path.parent() { let _ = std::fs::create_dir_all(d); }
        let _ = std::fs::write(&path, serde_json::Value::Object(map).to_string());
    }

    /// Rounded bounding shape for an explicit frame rect
    /// (comp-off). 2026-12-19: animations used to CLEAR the
    /// shape for the whole run and resize drags never updated
    /// it, so every open/maximise/minimise/resize showed the
    /// square black corners the shape exists to cut. ~20
    /// rectangles per step is nothing; do it every step.
    fn shape_frame_rect(&self, frame: Window, w: u32, h: u32) {
        use x11rb::protocol::shape::{self, SK, SO};
        if self.comp.is_some() { return; }
        let r = self.theme.metrics.window_radius.round() as i32;
        let rects = rounded_rects(w as i32, h as i32, r, true, true);
        let _ = shape::rectangles(&self.conn, SO::SET, SK::BOUNDING, ClipOrdering::UNSORTED, frame, 0, 0, &rects);
        let input = [Rectangle { x: 0, y: 0, width: w.min(u16::MAX as u32) as u16, height: h.min(u16::MAX as u32) as u16 }];
        let _ = shape::rectangles(&self.conn, SO::SET, SK::INPUT, ClipOrdering::UNSORTED, frame, 0, 0, &input);
    }

    /// EWMH strut insets (left, right, top, bottom) from
    /// viewable non-client windows (panel on any edge,
    /// dock when reserve_space). Owner items 26/28:
    /// panel/dock position must move the work area, not
    /// just the bar. None when no strut exists (legacy
    /// panel) so the caller falls back to panel_height.
    fn strut_insets(&self) -> Option<(i32, i32, i32, i32)> {
        let mut cache = self.dock_reserve_cache.borrow_mut();
        if let Some((t, v)) = *cache {
            if t.elapsed() < std::time::Duration::from_millis(400) {
                return if v == (-1, -1, -1, -1) { None } else { Some(v) };
            }
        }
        let mut insets: Option<(i32, i32, i32, i32)> = None;
        let strut_atom = self.conn.intern_atom(true, b"_NET_WM_STRUT")
            .ok().and_then(|c| c.reply().ok()).map(|r| r.atom).unwrap_or(0);
        if let Ok(tree) = self.conn.query_tree(self.root) {
            if let Ok(reply) = tree.reply() {
                for w in reply.children {
                    if self.clients.contains_key(&w)
                        || self.frame_of.contains_key(&w)
                        || w == self.desktop_win
                    {
                        continue;
                    }
                    let viewable = self.conn.get_window_attributes(w)
                        .ok().and_then(|c| c.reply().ok())
                        .map(|a| a.map_state == MapState::VIEWABLE)
                        .unwrap_or(false);
                    if !viewable {
                        continue;
                    }
                    let mut vals = markhor_x11::get_cardinals(&self.conn, w, self.atoms.net_wm_strut_partial);
                    if vals.len() < 4 && strut_atom != 0 {
                        vals = markhor_x11::get_cardinals(&self.conn, w, strut_atom);
                    }
                    if vals.len() >= 4 {
                        let cur = insets.unwrap_or((0, 0, 0, 0));
                        insets = Some((
                            cur.0.max(vals[0] as i32),
                            cur.1.max(vals[1] as i32),
                            cur.2.max(vals[2] as i32),
                            cur.3.max(vals[3] as i32),
                        ));
                    }
                }
            }
        }
        *cache = Some((std::time::Instant::now(), insets.unwrap_or((-1, -1, -1, -1))));
        insets
    }

    /// R28: work area of one monitor. Strut insets are
    /// distances from the SCREEN edges; an inset only
    /// bites the monitor that touches that edge (panel on
    /// the primary's top must not shrink the second
    /// monitor). Legacy fallback (no struts): menu bar +
    /// dock reserve on the primary only.
    fn workarea_on(&self, mon: markhor_x11::Monitor)
        -> (i32, i32, u32, u32)
    {
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        if let Some((l, r, t, b)) = self.strut_insets() {
            let li = if mon.x <= 0 { (l - mon.x).max(0) } else { 0 };
            let ti = if mon.y <= 0 { (t - mon.y).max(0) } else { 0 };
            let ri = if mon.right() >= sw as i32 {
                (r - (sw as i32 - mon.right())).max(0) } else { 0 };
            let bi = if mon.bottom() >= sh as i32 {
                (b - (sh as i32 - mon.bottom())).max(0) } else { 0 };
            return (
                mon.x + li,
                mon.y + ti,
                (mon.w - li - ri).max(1) as u32,
                (mon.h - ti - bi).max(1) as u32,
            );
        }
        if mon.primary {
            let top = self.theme.metrics.panel_height;
            let cfg = markhor_core::read_toml_json(
                &markhor_core::config_file("dock.toml"));
            let reserve = dock_band_reserve(&self.theme.metrics, &cfg);
            (mon.x, mon.y + top, mon.w.max(1) as u32,
             (mon.h - top - reserve).max(1) as u32)
        } else {
            (mon.x, mon.y, mon.w.max(1) as u32,
             mon.h.max(1) as u32)
        }
    }

    fn workarea(&self) -> (i32, i32, u32, u32) {
        // Published _NET_WORKAREA + placement default:
        // the primary monitor's work area.
        self.workarea_on(
            markhor_x11::primary_monitor(&self.conn, self.screen))
    }

    fn monitor_for_client(&self, c: &Client) -> markhor_x11::Monitor {
        let mons = markhor_x11::monitors(&self.conn, self.screen);
        markhor_x11::monitor_at(&mons,
            c.x + c.w as i32 / 2, c.y + c.h as i32 / 2)
            .unwrap_or_else(|| markhor_x11::primary_monitor(
                &self.conn, self.screen))
    }

    fn workarea_for_client(&self, c: &Client) -> (i32, i32, u32, u32) {
        self.workarea_on(self.monitor_for_client(c))
    }

    /// v0.0.229: the wallpaper spec for the current
    /// Space from wallpapers.toml v2 (per-Place override
    /// -> default -> theme preset fallback), resolved
    /// for the appearance mode. One model, shared with
    /// Settings/Photos/lock/saver — the old split-brain
    /// (Settings wrote theme.toml, desktop read
    /// wallpapers.toml, Photos wrote key "0") is gone.
    fn wallpaper_spec(&self) -> markhor_theme::wallpaper::Spec {
        markhor_theme::wallpaper::Store::load()
            .effective(self.current_desktop as usize, &self.theme.theme)
    }

    /// Cache identity: spec + image file stamp + the
    /// fallback token + appearance, so a mode/bg/file
    /// change re-renders even when the file name does
    /// not change.
    fn wallpaper_cache_key(&self, spec: &markhor_theme::wallpaper::Spec) -> String {
        let stamp = spec
            .image_file()
            .and_then(markhor_theme::wallpaper_path)
            .and_then(|p| std::fs::metadata(&p).ok())
            .map(|md| {
                format!(
                    "{}:{}",
                    md.len(),
                    md.modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_nanos())
                        .unwrap_or(0)
                )
            })
            .unwrap_or_default();
        format!(
            "{}|{}|{}|{}",
            spec.key(),
            stamp,
            self.theme.theme.colors.wallpaper_fallback,
            self.theme.theme.mode
        )
    }

    fn render_wallpaper(
        &self,
        spec: &markhor_theme::wallpaper::Spec,
    ) -> Option<(Pixmap, render::Picture, bool, cairo::ImageSurface)> {
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let mut target = markhor_render::new_surface(sw as i32, sh as i32);
        let decoded = {
            let ctx = cairo::Context::new(&target).ok()?;
            markhor_render::paint_wallpaper(
                &ctx,
                spec,
                &self.theme.theme,
                0.0,
                0.0,
                sw as f64,
                sh as f64,
            )
        };
        let pix = self.conn.generate_id().ok()?;
        self.conn.create_pixmap(24, pix, self.root, sw, sh).ok()?;
        markhor_render::present(&self.conn, pix, &mut target, 0, 0);
        let format = markhor_x11::find_pict_format(&self.conn, 24, false)?;
        let pic = self.conn.generate_id().ok()?;
        render::create_picture(
            &self.conn,
            pic,
            pix,
            format,
            &render::CreatePictureAux::new(),
        )
        .ok()?;
        Some((pix, pic, decoded, target))
    }

    /// Rebuild the screen-sized wallpaper when the spec
    /// or screen size changes, publish it as the root
    /// pixmap, and hand its picture to the compositor.
    fn refresh_wallpaper(&mut self, force: bool) {
        let spec = self.wallpaper_spec();
        let key = self.wallpaper_cache_key(&spec);
        let size = markhor_x11::screen_size(&self.conn, self.screen);
        if !force
            && self.wallpaper_pixmap.is_some()
            && self.wallpaper_key.as_deref() == Some(key.as_str())
            && self.wallpaper_size == size
        {
            return;
        }
        if let Some(c) = &mut self.comp {
            c.set_background_picture(None);
        }
        if let Some(pic) = self.wallpaper_picture.take() {
            let _ = render::free_picture(&self.conn, pic);
        }
        if let Some(pix) = self.wallpaper_pixmap.take() {
            let _ = self.conn.free_pixmap(pix);
        }
        self.wallpaper_key = Some(key);
        self.wallpaper_size = size;
        if let Some((pix, pic, decoded, surface)) = self.render_wallpaper(&spec) {
            // v0.1.4 stage 2: crossfade compositor-on (blend
            // old -> new into the background pixmap per frame);
            // comp-off is a clean instant swap — a full-screen
            // PutImage per frame is what the weak remote box
            // cannot afford, and the desktop window covers the
            // root there anyway.
            let fade_dur = self.theme.metrics.scaled_ms(self.theme.metrics.wallpaper_animation_ms);
            let old = self.wallpaper_surface.replace(surface);
            self.wp_fade = match (self.comp.is_some(), fade_dur > 0, old) {
                (true, true, Some(o)) if o.width() == size.0 as i32 && o.height() == size.1 as i32 =>
                    Some((markhor_appkit::Entrance::named(fade_dur, "wallpaper"), o)),
                _ => None,
            };
            self.wallpaper_pixmap = Some(pix);
            self.wallpaper_picture = Some(pic);
            if let Some(c) = &mut self.comp {
                c.set_background_picture(Some(pic));
            }
            if decoded {
                markhor_core::log(
                    "markhor-wm",
                    &format!("WALLPAPER_OK {} {}x{}", spec.key(), size.0, size.1),
                );
            } else {
                markhor_core::log(
                    "markhor-wm",
                    &format!("WALLPAPER_FALLBACK {}", spec.key()),
                );
            }
        } else {
            markhor_core::log("markhor-wm", &format!("WALLPAPER_FALLBACK {}", spec.key()));
        }
        self.apply_root_background();
        // The decoded source + screen target surfaces are
        // dropped by now; return their arena pages (v0.0.15).
        self.tick_wp_fade();
        markhor_render::trim_heap();
    }

    /// Create the desktop drop window (v0.0.32): full-screen,
    /// override-redirect, _NET_WM_WINDOW_TYPE_DESKTOP, stacked
    /// at the bottom. It must have a full BOUNDING shape to
    /// be the window under the pointer (an empty bounding
    /// shape drops it from the query_pointer chain even with
    /// a full input shape — proven in the v0.0.32 proof), so
    /// invisibility comes from painting: transparent ARGB
    /// when composited, the wallpaper pixmap as its
    /// background when comp-off (apply_root_background keeps
    /// it in sync). Panel/Dock/widgets/clients stack above
    /// it and keep their own pointer areas.
    fn create_desktop_window(&mut self) {
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let win = if self.comp.is_some() {
            markhor_x11::create_argb_window(
                &self.conn,
                self.screen,
                self.root,
                0,
                0,
                sw,
                sh,
                self.visual,
                self.colormap,
                EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION | EventMask::EXPOSURE | EventMask::PROPERTY_CHANGE,
                true,
            )
            .ok()
        } else {
            markhor_x11::create_window(
                &self.conn,
                self.root,
                0,
                0,
                sw,
                sh,
                EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION | EventMask::EXPOSURE | EventMask::PROPERTY_CHANGE,
                true,
            )
            .ok()
        };
        let Some(win) = win else {
            self.desktop_log("DESKTOP_DROP_UNAVAILABLE window-create-failed".to_string());
            return;
        };
        markhor_x11::set_str_property(
            &self.conn,
            win,
            AtomEnum::WM_NAME.into(),
            AtomEnum::STRING.into(),
            "markhor-desktop",
        );
        markhor_x11::set_str_property(
            &self.conn,
            win,
            AtomEnum::WM_CLASS.into(),
            AtomEnum::STRING.into(),
            "markhor-desktop\0Markhor-desktop\0",
        );
        let _ = self.conn.change_property32(
            PropMode::REPLACE,
            win,
            self.atoms.net_wm_window_type,
            AtomEnum::ATOM,
            &[self.atoms.net_wm_window_type_desktop],
        );
        // Comp-off the window is depth-24: give it the
        // wallpaper as background so it is indistinguishable
        // from the root it covers. Comp-on it stays
        // transparent ARGB (background_pixel 0 from
        // create_argb_window) over the composited wallpaper.
        if self.comp.is_none() {
            if let Some(pix) = self.wallpaper_pixmap {
                let _ = self.conn.change_window_attributes(
                    win,
                    &ChangeWindowAttributesAux::new().background_pixmap(pix),
                );
            }
        }
        markhor_appkit::xdnd::set_aware(&self.conn, win, &self.xdnd);
        let _ = self.conn.map_window(win);
        // Bottom of the stack: below the lowest viewable sibling.
        if let Ok(cookie) = self.conn.query_tree(self.root) {
            if let Ok(tree) = cookie.reply() {
                if let Some(sib) = tree.children.iter().copied().find(|&c| {
                    c != win
                        && self
                            .conn
                            .get_window_attributes(c)
                            .ok()
                            .and_then(|a| a.reply().ok())
                            .map(|a| a.map_state == MapState::VIEWABLE)
                            .unwrap_or(false)
                }) {
                    let _ = self.conn.configure_window(
                        win,
                        &ConfigureWindowAux::new().sibling(sib).stack_mode(StackMode::BELOW),
                    );
                }
            }
        }
        // Publish for proofs/tools that need the target id.
        if let Ok(cookie) = self.conn.intern_atom(false, b"_MARKHOR_DESKTOP_WINDOW") {
            if let Ok(rep) = cookie.reply() {
                markhor_x11::set_cardinal(&self.conn, self.root, rep.atom, &[win]);
            }
        }
        let _ = self.conn.flush();
        self.desktop_win = win;
        self.desktop_log(format!(
            "DESKTOP_DROP_READY win={:#x} dest={}",
            win,
            Self::desktop_dir().map(|d| d.to_string_lossy().to_string()).unwrap_or_default()
        ));
    }

    /// ~/Desktop, the desktop drop destination (v0.0.32).
    fn desktop_dir() -> Option<std::path::PathBuf> {
        std::env::var("HOME")
            .ok()
            .filter(|h| !h.is_empty())
            .map(|h| std::path::PathBuf::from(h).join("Desktop"))
    }

    fn desktop_log(&self, msg: String) {
        println!("{}", msg);
        markhor_core::log("markhor-wm", &msg);
    }

    /// Label chip geometry for the desktop highlight: centred
    /// below the panel. Pure from tokens + measured text.
    fn desktop_chip_rect(&self, label: &str) -> (i32, i32, i32, i32) {
        let m = &self.theme.metrics;
        let (sw, _sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let surf = markhor_render::new_surface(4, 4);
        let ctx = cairo::Context::new(&surf).unwrap();
        let text_w = markhor_render::text_size(
            &ctx,
            &m.font_family,
            m.font_size,
            markhor_render::Weight::Semibold,
            label,
        )
        .0 as i32;
        let w = text_w + m.spacing_lg * 2;
        let h = m.button_height + m.spacing_sm;
        ((sw as i32 - w) / 2, m.panel_height + m.spacing_md, w, h)
    }

    /// Show (or repaint on action change) the desktop drop
    /// highlight: accent border frame inset from the screen
    /// edge + a "Drop to move/copy into Desktop" chip, with a
    /// translucent accent wash inside when composited. The
    /// window is override-redirect, has an empty INPUT shape
    /// (never the window under the pointer, so target
    /// discovery and clicks pass through), and is stacked
    /// BELOW the lowest viewable window so app windows, panel
    /// and Dock occlude it — it highlights the desktop, not
    /// the whole screen. Comp-off, its BOUNDING shape is only
    /// the border strips + chip (a depth-24 full-screen wash
    /// would paint opaque over the wallpaper).
    fn desktop_highlight_show(&mut self, action: markhor_appkit::xdnd::Action) {
        if self.desktop_highlight.is_some() && self.desktop_highlight_action == Some(action) {
            return;
        }
        self.desktop_highlight_hide();
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let (sw, sh) = (sw as i32, sh as i32);
        let comp_on = self.comp.is_some();
        let win = if comp_on {
            markhor_x11::create_argb_window(
                &self.conn,
                self.screen,
                self.root,
                0,
                0,
                sw as u16,
                sh as u16,
                self.visual,
                self.colormap,
                EventMask::EXPOSURE,
                true,
            )
            .ok()
        } else {
            markhor_x11::create_window(
                &self.conn,
                self.root,
                0,
                0,
                sw as u16,
                sh as u16,
                EventMask::EXPOSURE,
                true,
            )
            .ok()
        };
        let Some(win) = win else { return };
        markhor_x11::set_str_property(
            &self.conn,
            win,
            AtomEnum::WM_NAME.into(),
            AtomEnum::STRING.into(),
            "markhor-wm desktop drop highlight",
        );
        let label = format!("Drop to {} into Desktop", action.name());
        let chip = self.desktop_chip_rect(&label);
        let inset = m.spacing_md;
        let border = m.desktop_drop_border_px.max(1);
        {
            use x11rb::protocol::shape::{self, SK, SO};
            let none: [Rectangle; 0] = [];
            let _ = shape::rectangles(
                &self.conn,
                SO::SET,
                SK::INPUT,
                ClipOrdering::UNSORTED,
                win,
                0,
                0,
                &none,
            );
            if !comp_on {
                let rects = [
                    Rectangle { x: inset as i16, y: inset as i16, width: (sw - inset * 2) as u16, height: border as u16 },
                    Rectangle { x: inset as i16, y: (sh - inset - border) as i16, width: (sw - inset * 2) as u16, height: border as u16 },
                    Rectangle { x: inset as i16, y: inset as i16, width: border as u16, height: (sh - inset * 2) as u16 },
                    Rectangle { x: (sw - inset - border) as i16, y: inset as i16, width: border as u16, height: (sh - inset * 2) as u16 },
                    Rectangle { x: chip.0 as i16, y: chip.1 as i16, width: chip.2 as u16, height: chip.3 as u16 },
                ];
                let _ = shape::rectangles(
                    &self.conn,
                    SO::SET,
                    SK::BOUNDING,
                    ClipOrdering::UNSORTED,
                    win,
                    0,
                    0,
                    &rects,
                );
            }
        }
        let _ = self.conn.map_window(win);
        // Stack below the lowest viewable sibling (above the
        // wallpaper, below everything else).
        if let Ok(cookie) = self.conn.query_tree(self.root) {
            if let Ok(tree) = cookie.reply() {
                let sibling = tree.children.iter().copied().find(|&c| {
                    c != win
                        && c != self.desktop_win
                        && self
                            .conn
                            .get_window_attributes(c)
                            .ok()
                            .and_then(|a| a.reply().ok())
                            .map(|a| a.map_state == MapState::VIEWABLE)
                            .unwrap_or(false)
                });
                match sibling {
                    Some(sib) => {
                        let _ = self.conn.configure_window(
                            win,
                            &ConfigureWindowAux::new()
                                .sibling(sib)
                                .stack_mode(StackMode::BELOW),
                        );
                    }
                    None if self.desktop_win != 0 => {
                        let _ = self.conn.configure_window(
                            win,
                            &ConfigureWindowAux::new()
                                .sibling(self.desktop_win)
                                .stack_mode(StackMode::ABOVE),
                        );
                    }
                    None => {}
                }
            }
        }
        // Paint.
        let mut surface = markhor_render::new_surface(sw, sh);
        {
            let ctx = cairo::Context::new(&surface).unwrap();
            let accent = t.colors.c(&t.colors.accent);
            if comp_on {
                markhor_render::set(&ctx, accent.with_alpha(m.desktop_drop_fill_alpha));
                ctx.rectangle(
                    inset as f64,
                    inset as f64,
                    (sw - inset * 2) as f64,
                    (sh - inset * 2) as f64,
                );
                let _ = ctx.fill();
            }
            markhor_render::stroke_rounded(
                &ctx,
                inset as f64 + border as f64 / 2.0,
                inset as f64 + border as f64 / 2.0,
                (sw - inset * 2 - border) as f64,
                (sh - inset * 2 - border) as f64,
                m.radius_lg,
                accent.with_alpha(1.0),
                border as f64,
            );
            // 2026-12-21: the chip carries a label, so it
            // is a filled pair; the border/wash above keep
            // the raw accent (no ink on them). Hardcoded
            // white on raw dark blue measured 3.65:1.
            let (chip_fill, chip_ink) = t.colors.accent_pair();
            markhor_render::fill_rounded(
                &ctx,
                chip.0 as f64,
                chip.1 as f64,
                chip.2 as f64,
                chip.3 as f64,
                m.radius_lg,
                chip_fill,
            );
            markhor_render::draw_text_box_vcenter(
                &ctx,
                chip.0 as f64,
                chip.1 as f64,
                chip.2 as f64,
                chip.3 as f64,
                &m.font_family,
                m.font_size,
                markhor_render::Weight::Semibold,
                chip_ink,
                &label,
                true,
            );
        }
        markhor_render::present(&self.conn, win, &mut surface, 0, 0);
        let _ = self.conn.flush();
        self.desktop_highlight = Some(win);
        self.desktop_highlight_action = Some(action);
        if let Some(c) = &mut self.comp {
            c.dirty = true;
            c.request_full();
        }
        self.desktop_log(format!(
            "DESKTOP_DROP_HIGHLIGHT action={} comp={}",
            action.name(),
            if comp_on { "on" } else { "off" }
        ));
    }

    fn desktop_highlight_hide(&mut self) {
        if let Some(win) = self.desktop_highlight.take() {
            let _ = self.conn.destroy_window(win);
            let _ = self.conn.flush();
            if let Some(c) = &mut self.comp {
                c.dirty = true;
                c.request_full();
            }
        }
        self.desktop_highlight_action = None;
    }

    /// XDND target events on the root window (desktop
    /// background). Returns true when consumed. Internal
    /// Files drags and external X11 sources speak the same
    /// protocol here; the proposed action is honoured
    /// (Files proposes move plain / copy with Alt over the
    /// desktop; external sources propose their own).
    fn handle_desktop_xdnd(&mut self, e: &ClientMessageEvent) -> bool {
        use markhor_appkit::xdnd::{self, Action};
        let atoms = self.xdnd;
        let data = e.data.as_data32();
        if e.type_ == atoms.enter {
            let source = data[0];
            let version = match data[1] >> 24 {
                0 => 1,
                v => v.min(xdnd::XDND_VERSION),
            };
            let types = xdnd::enter_types(&self.conn, &atoms, source, &data);
            let supported = atoms.choose_type(&types).is_some();
            self.desktop_log(format!(
                "DESKTOP_XDND_ENTER source={:#x} version={} types={} supported={}",
                source,
                version,
                types.iter().map(|t| atoms.type_name(*t)).collect::<Vec<_>>().join(","),
                supported
            ));
            self.desktop_hover = Some(DesktopHover {
                source,
                version,
                types,
                action: Action::Copy,
                accept: false,
            });
            true
        } else if e.type_ == atoms.position {
            let source = data[0];
            let proposed = atoms.action_of(data[4]);
            let action = xdnd::negotiate(proposed);
            let Some(hover) = self.desktop_hover.as_ref().filter(|h| h.source == source) else {
                xdnd::send_status(&self.conn, &atoms, self.desktop_win, source, false, Action::Copy);
                return true;
            };
            let accept = atoms.choose_type(&hover.types).is_some()
                && Self::desktop_dir().is_some()
                && self.mc.is_none();
            let changed = hover.accept != accept || hover.action != action;
            if let Some(h) = &mut self.desktop_hover {
                h.accept = accept;
                h.action = action;
            }
            xdnd::send_status(&self.conn, &atoms, self.desktop_win, source, accept, action);
            if changed {
                self.desktop_log(format!(
                    "DESKTOP_XDND_POSITION accept={} action={} dest={}",
                    accept,
                    action.name(),
                    Self::desktop_dir().map(|d| d.to_string_lossy().to_string()).unwrap_or_default()
                ));
            }
            if accept {
                self.desktop_highlight_show(action);
            } else {
                self.desktop_highlight_hide();
            }
            true
        } else if e.type_ == atoms.leave {
            let source = data[0];
            if self.desktop_hover.as_ref().map(|h| h.source == source).unwrap_or(false) {
                self.desktop_hover = None;
                self.desktop_highlight_hide();
                self.desktop_log(format!("DESKTOP_XDND_LEAVE source={:#x}", source));
            }
            true
        } else if e.type_ == atoms.drop {
            let (source, time) = (data[0], data[2]);
            let hover = if self.desktop_hover.as_ref().map(|h| h.source == source).unwrap_or(false) {
                self.desktop_hover.take()
            } else {
                None
            };
            self.desktop_highlight_hide();
            match hover {
                Some(h) if h.accept && atoms.choose_type(&h.types).is_some() => {
                    let chosen = atoms.choose_type(&h.types).unwrap();
                    self.desktop_log(format!(
                        "DESKTOP_XDND_DROP source={:#x} action={} type={}",
                        source,
                        h.action.name(),
                        atoms.type_name(chosen)
                    ));
                    self.desktop_pending = Some(DesktopPending {
                        source,
                        version: h.version,
                        action: h.action,
                        chosen,
                        deadline: std::time::Instant::now()
                            + std::time::Duration::from_secs(15),
                        incr: None,
                        prop: 0,
                    });
                    let _ = self.conn.convert_selection(
                        self.desktop_win,
                        atoms.selection,
                        chosen,
                        atoms.selection,
                        time,
                    );
                    let _ = self.conn.flush();
                }
                other => {
                    let version = other.map(|h| h.version).unwrap_or(xdnd::XDND_VERSION);
                    xdnd::send_finished(&self.conn, &atoms, self.desktop_win, source, version, false, Action::Copy);
                    self.desktop_log(format!(
                        "DESKTOP_XDND_FINISHED success=false action=copy items=0 rejected=1 source={:#x}",
                        source
                    ));
                }
            }
            true
        } else {
            false
        }
    }

    /// The XdndSelection payload for a desktop drop arrived:
    /// transfer into ~/Desktop and answer XdndFinished with
    /// the action actually performed (move only when every
    /// item landed and none was already there).
    fn handle_desktop_selection(&mut self, e: &SelectionNotifyEvent) {
        use markhor_appkit::xdnd::{self, Action};
        let atoms = self.xdnd;
        if self.desktop_pending.is_none() { return }
        let dest = Self::desktop_dir().unwrap_or_default();
        if e.property == 0 {
            let p = self.desktop_pending.take().unwrap();
            xdnd::send_finished(&self.conn, &atoms, self.desktop_win, p.source, p.version, false, Action::Copy);
            self.desktop_log(format!("DESKTOP_XDND_FINISHED success=false action=copy items=0 reason=refused dest={}", dest.to_string_lossy()));
            return;
        }
        let reply = self.conn
            .get_property(false, self.desktop_win, e.property, AtomEnum::ANY, 0, 4_000_000)
            .ok().and_then(|c| c.reply().ok());
        let Some(reply) = reply else {
            let _ = self.conn.delete_property(self.desktop_win, e.property);
            let _ = self.conn.flush();
            let p = self.desktop_pending.take().unwrap();
            xdnd::send_finished(&self.conn, &atoms, self.desktop_win, p.source, p.version, false, Action::Copy);
            self.desktop_log(format!("DESKTOP_XDND_FINISHED success=false action=copy items=0 reason=unreadable dest={}", dest.to_string_lossy()));
            return;
        };
        if reply.type_ == atoms.incr {
            // v0.0.35 INCR: delete signals readiness, chunks then
            // arrive as PropertyNotify on the desktop window.
            let lower = reply.value32().and_then(|mut v| v.next()).unwrap_or(0);
            if let Some(p) = &mut self.desktop_pending {
                p.incr = Some(xdnd::IncrReceiver::new());
                p.prop = e.property;
                p.deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            }
            self.desktop_log(format!("DESKTOP_XDND_INCR_BEGIN lower={} dest={}", lower, dest.to_string_lossy()));
            let _ = self.conn.delete_property(self.desktop_win, e.property);
            let _ = self.conn.flush();
            return;
        }
        let _ = self.conn.delete_property(self.desktop_win, e.property);
        let _ = self.conn.flush();
        let p = self.desktop_pending.take().unwrap();
        self.finish_desktop_drop(p, &reply.value);
    }

    /// An INCR chunk landed on the desktop window (v0.0.35).
    fn handle_desktop_incr_chunk(&mut self, atom: Atom) {
        use markhor_appkit::xdnd::{self, Action};
        let atoms = self.xdnd;
        let reply = self.conn
            .get_property(true, self.desktop_win, atom, AtomEnum::ANY, 0, 4_000_000)
            .ok().and_then(|c| c.reply().ok());
        let _ = self.conn.flush();
        let chunk = reply.map(|r| r.value).unwrap_or_default();
        let result = match &mut self.desktop_pending {
            Some(p) => {
                p.deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
                p.incr.as_mut().map(|r| r.push(&chunk))
            }
            None => None,
        };
        match result {
            Some(Ok(Some(bytes))) => {
                let p = self.desktop_pending.take().unwrap();
                let chunks = p.incr.as_ref().map(|r| r.chunks).unwrap_or(0);
                self.desktop_log(format!("DESKTOP_XDND_INCR_DONE bytes={} chunks={}", bytes.len(), chunks));
                self.finish_desktop_drop(p, &bytes);
            }
            Some(Ok(None)) => {}
            Some(Err(err)) => {
                let p = self.desktop_pending.take().unwrap();
                xdnd::send_finished(&self.conn, &atoms, self.desktop_win, p.source, p.version, false, Action::Copy);
                self.desktop_log(format!("DESKTOP_XDND_FINISHED success=false action=copy items=0 incr=1 error={}", err));
            }
            None => {}
        }
    }

    fn finish_desktop_drop(&mut self, p: DesktopPending, bytes: &[u8]) {
        use markhor_appkit::xdnd::{self, Action};
        let atoms = self.xdnd;
        let dest = Self::desktop_dir().unwrap_or_default();
        let text = String::from_utf8_lossy(bytes).to_string();
        let paths = if p.chosen == atoms.gnome_copied_files {
            xdnd::parse_gnome(&text).map(|(_, ps)| ps).unwrap_or_default()
        } else {
            xdnd::parse_uri_list(&text)
        };
        if std::fs::create_dir_all(&dest).is_err() {
            xdnd::send_finished(&self.conn, &atoms, self.desktop_win, p.source, p.version, false, Action::Copy);
            self.desktop_log(format!("DESKTOP_XDND_FINISHED success=false action=copy items=0 reason=no-desktop-dir dest={}", dest.to_string_lossy()));
            return;
        }
        let (success, performed, items) = xdnd::transfer_to_dir(paths, &dest, p.action);
        xdnd::send_finished(&self.conn, &atoms, self.desktop_win, p.source, p.version, success, performed);
        self.desktop_log(format!(
            "DESKTOP_XDND_FINISHED success={} action={} items={} dest={}",
            success, performed.name(), items, dest.to_string_lossy()
        ));
        let source_is_files = self.conn
            .get_property(false, p.source, AtomEnum::WM_CLASS, AtomEnum::ANY, 0, 64)
            .ok().and_then(|c| c.reply().ok())
            .map(|r| String::from_utf8_lossy(&r.value).contains("markhor-files"))
            .unwrap_or(false);
        if !source_is_files {
            let (title, body) = if success {
                (format!("{} {} item{} to Desktop", if performed == Action::Move { "Moved" } else { "Copied" }, items, if items == 1 { "" } else { "s" }),
                 dest.to_string_lossy().to_string())
            } else {
                ("Desktop drop failed".to_string(), "Nothing was transferred".to_string())
            };
            let _ = std::process::Command::new("notify-send")
                .args(["-a", "Markhor", &title, &body])
                .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
                .spawn();
        }
    }

    /// Bounded wait for a desktop drop conversion.
    fn desktop_xdnd_tick(&mut self) {
        if self
            .desktop_pending
            .as_ref()
            .map(|p| std::time::Instant::now() >= p.deadline)
            .unwrap_or(false)
        {
            let p = self.desktop_pending.take().unwrap();
            markhor_appkit::xdnd::send_finished(
                &self.conn,
                &self.xdnd,
                self.desktop_win,
                p.source,
                p.version,
                false,
                markhor_appkit::xdnd::Action::Copy,
            );
            self.desktop_log("DESKTOP_XDND_FINISHED success=false action=copy items=0 timeout=1".to_string());
        }
    }

    /// Item I1: the desktop right-click menu. Items are the
    /// ones that genuinely act here: Change Wallpaper…
    /// opens Settings -> Wallpaper (v0.0.229; it used to
    /// blind-cycle this Place's wallpaper with no preview
    /// — the exact defect the preview page fixes). (Sort
    /// By / Use Stacks are omitted — Markhor has no
    /// desktop-icon layer to sort.)

    // ---- S2-030 desktop icons (audit 2026-12-20) -------------
    // Real ~/Desktop items on the desktop window: select,
    // double-click open, drag to reposition (persisted in
    // desktop-icons.json), wm.toml `desktop_icons = false` hides.
    fn desktop_icon_positions() -> std::collections::HashMap<String, (i32, i32)> {
        std::fs::read_to_string(markhor_core::config_file("desktop-icons.json")).ok()
            .and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }
    fn draw_desktop_icons(&mut self, force: bool) {
        if self.desktop_win == 0 { return; }
        let on = wm_cfg().get("desktop_icons").and_then(|v| v.as_bool()).unwrap_or(true);
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let mut items: Vec<std::path::PathBuf> = if on {
            Self::desktop_dir().and_then(|d| std::fs::read_dir(d).ok())
                .map(|rd| rd.flatten().map(|e| e.path())
                    .filter(|p| !p.file_name().map(|n| n.to_string_lossy().starts_with('.')).unwrap_or(true)).collect())
                .unwrap_or_default()
        } else { Vec::new() };
        items.sort_by_key(|p| (!p.is_dir(), p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default()));
        let stamp = format!("{}|{:?}|{:?}|{}x{}|{}|{:?}", on, items, self.desktop_icon_sel, sw, sh,
            self.theme.generation, self.wallpaper_key);
        if !force && stamp == self.desktop_icons_stamp { return; }
        self.desktop_icons_stamp = stamp;
        let _ = self.conn.clear_area(false, self.desktop_win, 0, 0, 0, 0);
        self.desktop_icons.clear();
        if !on { let _ = self.conn.flush(); return; }
        let m = self.theme.metrics.clone(); let t = self.theme.theme.clone();
        let (cw, ch) = (96i32, (76 + (m.font_size * 2.4) as i32).max(104));
        let top = m.panel_height + 12;
        let rows = ((sh as i32 - top - 12) / ch).max(1);
        let pos = Self::desktop_icon_positions();
        for (i, path) in items.iter().enumerate() {
            let col = i as i32 / rows; let row = i as i32 % rows;
            let def = (sw as i32 - (col + 1) * (cw + 8), top + row * ch);
            let (x, y) = if self.desktop_drag.as_ref().map(|d| &d.0) == Some(path) {
                self.desktop_drag_pos
                    .or_else(|| path.file_name().and_then(|n| pos.get(&n.to_string_lossy().to_string()).copied()))
                    .unwrap_or(def)
            } else {
                path.file_name().and_then(|n| pos.get(&n.to_string_lossy().to_string()).copied()).unwrap_or(def)
            };
            let x = x.clamp(0, (sw as i32 - cw).max(0)); let y = y.clamp(top.min(sh as i32 - ch), (sh as i32 - ch).max(0));
            self.desktop_icons.push((x, y, cw, ch, path.clone()));
            let mut surf = markhor_render::new_surface(cw, ch);
            {
                let ctx = cairo::Context::new(&surf).unwrap();
                if self.comp.is_none() {
                    // Depth-24: start from the wallpaper crop, never alpha-black.
                    match &self.wallpaper_surface {
                        Some(wp) => { let _ = ctx.set_source_surface(wp, -x as f64, -y as f64); let _ = ctx.paint(); }
                        None => { markhor_render::set(&ctx, t.colors.c(&t.colors.wallpaper_fallback)); let _ = ctx.paint(); }
                    }
                }
                if self.desktop_icon_sel.as_ref() == Some(path) {
                    markhor_render::fill_rounded(&ctx, 2.0, 2.0, cw as f64 - 4.0, ch as f64 - 4.0, 10.0,
                        t.colors.c(&t.colors.accent).with_alpha(0.35));
                }
                let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let icon = if path.is_dir() { "folder" } else {
                    match path.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
                        Some("png"|"jpg"|"jpeg"|"gif"|"webp"|"svg") => "image-x-generic",
                        Some("mp3"|"flac"|"ogg"|"wav") => "audio-x-generic",
                        Some("mp4"|"mkv"|"webm") => "video-x-generic",
                        Some("pdf") => "application-pdf",
                        Some("zip"|"tar"|"gz"|"xz") => "package-x-generic",
                        Some("desktop") => "application-x-executable",
                        _ => "text-x-generic",
                    }
                };
                self.icons.draw_icon(&ctx, icon, &name, (cw as f64 - 52.0) / 2.0, 6.0, 52.0);
                // White label on a dark pill: readable on any wallpaper.
                markhor_render::fill_rounded(&ctx, 4.0, 62.0, cw as f64 - 8.0, ch as f64 - 66.0, 8.0, Rgba(0.05, 0.05, 0.08, 0.55));
                markhor_render::draw_text_box(&ctx, 6.0, 64.0, cw as f64 - 12.0, &m.font_family,
                    m.small_font_size, markhor_render::Weight::Semibold, Rgba(1.0, 1.0, 1.0, 1.0), &name, true);
            }
            markhor_render::present(&self.conn, self.desktop_win, &mut surf, x as i16, y as i16);
        }
        let _ = self.conn.flush();
    }
    fn open_desktop_item(&self, path: &std::path::Path) {
        let p = path.to_string_lossy().to_string();
        println!("DESKTOP_ICON_OPEN {}", p);
        markhor_core::log("markhor-wm", &format!("DESKTOP_ICON_OPEN {}", p));
        if path.is_dir() {
            markhor_core::apps::launch(&["markhor-files".into(), p]);
        } else if std::process::Command::new("xdg-open").arg(&p).spawn().is_err() {
            markhor_core::apps::launch(&["markhor-preview".into(), p]);
        }
    }

    // ---- S1-017 logout confirmation ---------------------------
    fn open_confirm_logout(&mut self) {
        if self.confirm_logout.is_some() { return; }
        let mon = markhor_x11::primary_monitor(&self.conn, self.screen);
        let (x, y, w, h) = markhor_x11::centered_rect(mon, 400, 180);
        let Ok(win) = markhor_x11::create_window(&self.conn, self.root,
            x as i16, y as i16, w as u16, h as u16,
            EventMask::BUTTON_PRESS | EventMask::KEY_PRESS | EventMask::EXPOSURE, true) else { return };
        markhor_x11::set_str_property(&self.conn, win, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), "markhor-confirm-logout");
        let _ = self.conn.map_window(win);
        self.confirm_logout = Some(win);
        self.draw_confirm_logout();
        let _ = self.conn.set_input_focus(InputFocus::PARENT, win, Time::CURRENT_TIME);
        println!("LOGOUT_CONFIRM_SHOWN");
        let _ = self.conn.flush();
    }
    fn draw_confirm_logout(&mut self) {
        let Some(win) = self.confirm_logout else { return };
        let m = self.theme.metrics.clone(); let t = self.theme.theme.clone();
        let mut surf = markhor_render::new_surface(400, 180);
        {
            let ctx = cairo::Context::new(&surf).unwrap();
            // 2026-12-21 grey-slab audit: the window was
            // never shaped, so the surface fill showed square
            // opaque corners outside the rounded border.
            // Clip + shape (below) to the card radius, like
            // every other own-window card.
            markhor_render::rounded_rect(&ctx, 0.0, 0.0, 400.0, 180.0, m.card_radius);
            ctx.clip();
            markhor_render::set(&ctx, t.colors.c(&t.colors.surface).with_alpha(1.0)); let _ = ctx.paint();
            markhor_render::stroke_rounded(&ctx, 0.0, 0.0, 400.0, 180.0, m.card_radius, t.colors.c(&t.colors.border), 1.0);
            markhor_render::draw_text_box(&ctx, 24.0, 24.0, 352.0, &m.font_family, m.font_size + 3.0,
                markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "Log out of Markhor?", true);
            markhor_render::draw_text_box(&ctx, 24.0, 62.0, 352.0, &m.font_family, m.font_size,
                markhor_render::Weight::Normal, t.colors.c(&t.colors.text),
                "Unsaved work in open apps may be lost.", true);
            // 2026-12-21: filled pair — this hand-rolled
            // Log Out hardcoded white on the raw accent
            // (3.65:1 on the dark blue, invisible on yellow).
            let (accent_fill, accent_ink) = t.colors.accent_pair();
            for (x, label, accent) in [(64.0, "Cancel", false), (216.0, "Log Out", true)] {
                let bg = if accent { accent_fill } else { t.colors.c(&t.colors.surface) };
                markhor_render::fill_rounded(&ctx, x, 122.0, 120.0, 36.0, 9.0, bg);
                markhor_render::stroke_rounded(&ctx, x + 0.5, 122.5, 119.0, 35.0, 9.0, t.colors.c(&t.colors.border), 1.0);
                let fg = if accent { accent_ink } else { t.colors.c(&t.colors.text) };
                markhor_render::draw_text_box_vcenter(&ctx, x, 122.0, 120.0, 36.0, &m.font_family,
                    m.font_size, markhor_render::Weight::Semibold, fg, label, true);
            }
        }
        markhor_render::shape_window_rounded(&self.conn, win, 0, 0, 400, 180, m.card_radius);
        markhor_render::present(&self.conn, win, &mut surf, 0, 0);
        let _ = self.conn.flush();
    }
    fn close_confirm_logout(&mut self) {
        if let Some(w) = self.confirm_logout.take() {
            let _ = self.conn.destroy_window(w);
            self.focus_fallback("logout-confirm-closed");
        }
    }

    fn open_desktop_menu(&mut self, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        let items = vec![
            MenuItem::new("New File", "new-file"),
            MenuItem::new("Create Launcher…", "create-launcher"),
            MenuItem::separator(),
            MenuItem::new("Change Wallpaper…", "wallpaper"),
            MenuItem::new("Display Settings…", "displays"),
            MenuItem::separator(),
            MenuItem::new("System Settings…", "settings"),
        ];
        self.menu.open(&self.conn, x, y, items);
        markhor_core::log("markhor-wm", "DESKTOP_MENU_OPEN");
    }

    fn desktop_menu_action(&mut self, action: &str) {
        match action {
            // Item P5c: New File lands in ~/Desktop (visible in
            // Files; Markhor has no desktop-icon layer by design).
            "new-file" => {
                if let Ok(home) = std::env::var("HOME") {
                    let dir = std::path::PathBuf::from(home).join("Desktop");
                    let _ = std::fs::create_dir_all(&dir);
                    let mut name = "Untitled".to_string();
                    let mut n = 1;
                    while dir.join(&name).exists() {
                        n += 1;
                        name = format!("Untitled {}", n);
                    }
                    let target = dir.join(&name);
                    if std::fs::File::create(&target).is_ok() {
                        markhor_core::log("markhor-wm", &format!("DESKTOP_NEW_FILE {}", target.display()));
                        println!("DESKTOP_NEW_FILE {}", target.display());
                    }
                }
            }
            "create-launcher" => {
                markhor_core::apps::launch(&["markhor-launcher".into(), "create".into()]);
            }
            "wallpaper" => {
                markhor_core::apps::launch(&["markhor-settings".into(), "--page".into(), "wallpaper".into()]);
            }
            "displays" => {
                markhor_core::apps::launch(&["markhor-settings".into(), "--page".into(), "displays".into()]);
            }
            "settings" => {
                markhor_core::apps::launch(&["markhor-settings".into()]);
            }
            _ => {}
        }
    }

    /// Publish the rendered wallpaper as _XROOTPMAP_ID.  When no
    /// wallpaper can be loaded, publish the wallpaper_fallback
    /// token colour — never the server's default black root.
    fn apply_root_background(&self) {
        if let Some(pix) = self.wallpaper_pixmap {
            let _ = self.conn.change_window_attributes(
                self.root,
                &ChangeWindowAttributesAux::new().background_pixmap(pix),
            );
            markhor_x11::set_cardinal(&self.conn, self.root, self.atoms.xrootpmap_id, &[pix]);
            let _ = self.conn.clear_area(false, self.root, 0, 0, 0, 0);
            // Keep the desktop drop window's background in
            // sync (comp-off it covers the root; comp-on it is
            // transparent ARGB and must NOT get the pixmap).
            if self.desktop_win != 0 && self.comp.is_none() {
                let _ = self.conn.change_window_attributes(
                    self.desktop_win,
                    &ChangeWindowAttributesAux::new().background_pixmap(pix),
                );
                let _ = self.conn.clear_area(false, self.desktop_win, 0, 0, 0, 0);
            }
            let _ = self.conn.flush();
            return;
        }
        let hex = self.theme.theme.colors.wallpaper_fallback.trim_start_matches('#');
        let px = u32::from_str_radix(hex, 16).unwrap_or(0xf5f5f7);
        let _ = self.conn.change_window_attributes(
            self.root,
            &ChangeWindowAttributesAux::new().background_pixel(px),
        );
        let _ = self.conn.clear_area(false, self.root, 0, 0, 0, 0);
        if self.desktop_win != 0 && self.comp.is_none() {
            let _ = self.conn.change_window_attributes(
                self.desktop_win,
                &ChangeWindowAttributesAux::new().background_pixel(px),
            );
            let _ = self.conn.clear_area(false, self.desktop_win, 0, 0, 0, 0);
        }
        // Publish a 1x1 pixmap of the colour as _XROOTPMAP_ID so tools
        // that read the root pixmap see the desktop colour.
        if let Ok(pix) = self.conn.generate_id() {
            if self.conn.create_pixmap(24, pix, self.root, 1, 1).is_ok() {
                if let Ok(gc) = self.conn.generate_id() {
                    let _ = self.conn.create_gc(gc, pix, &CreateGCAux::new().foreground(px));
                    let _ = self.conn.poly_fill_rectangle(pix, gc, &[Rectangle { x: 0, y: 0, width: 1, height: 1 }]);
                    let _ = self.conn.free_gc(gc);
                }
                markhor_x11::set_cardinal(&self.conn, self.root, self.atoms.xrootpmap_id, &[pix]);
            }
        }
        let _ = self.conn.flush();
    }

    fn publish_workarea(&self) {
        let (x, y, w, h) = self.workarea();
        println!("WORKAREA x={} y={} w={} h={}", x, y, w, h);
        let areas: Vec<u32> = (0..self.desktops.max(1)).flat_map(|_| [x as u32, y as u32, w, h]).collect();
        markhor_x11::set_cardinal(&self.conn, self.root, self.atoms.net_workarea, &areas);
        // S2-020: _NET_DESKTOP_GEOMETRY / _NET_DESKTOP_VIEWPORT
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        for (name, vals) in [(b"_NET_DESKTOP_GEOMETRY".as_slice(), vec![sw as u32, sh as u32]),
            (b"_NET_DESKTOP_VIEWPORT".as_slice(), vec![0u32; 2 * self.desktops.max(1) as usize])] {
            if let Ok(rep) = self.conn.intern_atom(false, name).ok().and_then(|c| c.reply().ok()).ok_or(()) {
                markhor_x11::set_cardinal(&self.conn, self.root, rep.atom, &vals);
            }
        }
    }

    /// v0.0.211 (owner maximised-under-Dock defect):
    /// maximise geometry was snapshotted at maximise
    /// time, so toggling Dock auto-hide / icon size
    /// while maximised left the window full-height
    /// under the Dock. Re-apply the live work area to
    /// every maximised (not fullscreen) window.
    fn relayout_maximised(&mut self) {
        self.publish_workarea();
        self.enforce_maximised_fullscreen(true);
    }

    /// v0.0.225 (owner: maximised window under the Dock):
    /// a maximised/fullscreen client's geometry is OWNED by
    /// the WM. ConfigureRequest / _NET_MOVERESIZE used to
    /// apply client-requested geometry over the flag, so an
    /// app restoring saved geometry (or asking for screen
    /// size) while flagged maximised slid under the Dock
    /// and nothing repaired it. Enforce the live work area
    /// (maximised) / screen (fullscreen, which wins over
    /// maximised) on every flagged window; change-gated, so
    /// the 500 ms poll can run it as a cheap repair sweep.
    /// Returns how many windows were repaired.
    fn enforce_maximised_fullscreen(&mut self, relayout_log: bool) -> usize {
        let (x, y, w, h) = self.workarea();
        let wins: Vec<Window> = self.clients.keys().copied().collect();
        let mut repaired = 0;
        for win in wins {
            // Mid-animation geometry is owned by tick_anim:
            // repairing a maximising window to its target here
            // (500 ms poll / ConfigureRequest) snapped it the
            // rest of the way — the maximise "jump". The next
            // poll after settle repairs any real drift.
            if self.anim.as_ref().map(|a| a.win) == Some(win) {
                continue;
            }
            let target = match self.clients.get(&win) {
                Some(cl) if cl.fullscreen => {
                    // r100fix1: fullscreen = monitor below
                    // the panel, repaired live if the panel
                    // edge moves.
                    let (fx, fy, fw, fh) = self.fullscreen_geometry(cl);
                    Some((fx, fy, fw, fh, true))
                }
                Some(cl) if cl.maximised => { let r = self.maximised_rect(cl); Some((r.0, r.1, r.2, r.3, false)) }
                _ => None,
            };
            let Some((tx, ty, tw, th, fs)) = target else { continue };
            let changed = match self.clients.get_mut(&win) {
                Some(cl) if cl.x != tx || cl.y != ty || cl.w != tw || cl.h != th => {
                    cl.x = tx; cl.y = ty; cl.w = tw; cl.h = th;
                    true
                }
                _ => false,
            };
            if changed {
                repaired += 1;
                if relayout_log && !fs {
                    println!("MAXIMISED_RELAYOUT win={} x={} y={} w={} h={}", win, x, y, w, h);
                }
                println!(
                    "{}_GEOMETRY_REPAIRED win={} x={} y={} w={} h={} bottom={}",
                    if fs { "FULLSCREEN" } else { "MAXIMISED" },
                    win, tx, ty, tw, th, ty + th as i32);
                markhor_core::log("markhor-wm", &format!(
                    "{}_GEOMETRY_REPAIRED win={} bottom={}",
                    if fs { "FULLSCREEN" } else { "MAXIMISED" }, win, ty + th as i32));
                self.layout(win);
            }
        }
        repaired
    }

    fn publish_clients(&self) {
        // Background (splash/utility/toolbar/skip-taskbar)
        // windows are not task-list citizens: publishing them
        // put stray non-closable tiles in the Dock (2026-12-29).
        let is_task = |w: &u32| {
            self.clients.get(w).map(|c| !c.background).unwrap_or(false)
        };
        let list: Vec<u32> = self.clients.keys().copied().filter(is_task).collect();
        let stacking: Vec<u32> = self.stacking.iter().copied().filter(is_task).collect();
        markhor_x11::set_window_list(&self.conn, self.root, self.atoms.net_client_list, &list);
        markhor_x11::set_window_list(&self.conn, self.root, self.atoms.net_client_list_stacking, &stacking);
        let active = self.active.unwrap_or(0);
        markhor_x11::set_window_list(&self.conn, self.root, self.atoms.net_active_window, &[active]);
    }

    fn set_wm_state(&self, c: &Client) {
        let mut states: Vec<Atom> = Vec::new();
        if c.maximised || c.fullscreen {
            states.push(self.atoms.net_wm_state_maximized_horz);
            states.push(self.atoms.net_wm_state_maximized_vert);
        }
        if c.minimised {
            states.push(self.atoms.net_wm_state_hidden);
        }
        if c.fullscreen {
            states.push(self.atoms.net_wm_state_fullscreen);
        }
        if c.above { states.push(self.atoms.net_wm_state_above); }
        if c.background { states.push(self.atoms.net_wm_state_skip_taskbar); }
        if c.modal { states.push(self.atoms.net_wm_state_modal); }
        let _ = self.conn.change_property(
            PropMode::REPLACE,
            c.win,
            self.atoms.net_wm_state,
            AtomEnum::ATOM,
            32,
            states.len() as u32,
            &states.iter().flat_map(|a| a.to_ne_bytes()).collect::<Vec<u8>>(),
        );
        let wm_state: u32 = if c.minimised { 3 } else { 1 }; // IconicState / NormalState
        let _ = self.conn.change_property32(
            PropMode::REPLACE,
            c.win,
            self.atoms.wm_state,
            self.atoms.wm_state,
            &[wm_state, 0],
        );
    }

    fn frame_client(&mut self, win: Window) {
        let dbg = std::env::var("MARKHOR_WM_DEBUG").is_ok();
        if self.clients.contains_key(&win) {
            return;
        }
        // Pre-map adoption hold: a backend window the Player
        // is about to reparent into its stage stays unmapped
        // and unframed (never a separate visible window).
        if self.adopt_hold(win) {
            return;
        }
        if dbg {
            markhor_core::log("markhor-wm", &format!("FRAME_TRY win={:#x}", win));
        }
        if self.mc.as_ref().map(|m| m.win) == Some(win) {
            let _ = self.conn.map_window(win);
            let _ = self.conn.configure_window(win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
            return;
        }
        let Some(geo) = markhor_x11::geometry(&self.conn, win) else {
            if dbg { markhor_core::log("markhor-wm", &format!("FRAME_SKIP win={:#x} no-geometry", win)); }
            return;
        };
        let attrs = self.conn.get_window_attributes(win).ok().and_then(|c| c.reply().ok());
        let was_mapped = attrs.as_ref().map(|a| a.map_state != MapState::UNMAPPED).unwrap_or(false);
        // Foreign screen locker (2026-12-29: light-locker
        // stranded non-closable on login): never frame, focus
        // or task-list it — dismiss it. WM_DELETE when the
        // app advertises it, else unmap + kill the client
        // (an override-redirect locker window otherwise sits
        // over the desktop forever with no close path; the
        // session autostart denylist stops it starting, this
        // covers one already running / D-Bus-activated).
        // Markhor's own lock is first-party and unaffected.
        {
            let (inst, class) = markhor_x11::window_class(&self.conn, win);
            if wmcore::is_foreign_locker_identity(&class, &inst) {
                println!("FOREIGN_LOCKER_SUPPRESSED win={:#x} class={} instance={}", win, class, inst);
                markhor_core::log("markhor-wm", &format!(
                    "FOREIGN_LOCKER_SUPPRESSED win={:#x} class={} instance={} (Markhor has its own lock)",
                    win, class, inst));
                let protocols = markhor_x11::get_cardinals(
                    &self.conn, win, self.atoms.wm_protocols);
                if protocols.contains(&self.atoms.wm_delete_window) {
                    self.close_client(win);
                } else {
                    let _ = self.conn.unmap_window(win);
                    let _ = self.conn.kill_client(win);
                    let _ = self.conn.flush();
                }
                return;
            }
        }
        if let Some(a) = attrs {
            if a.override_redirect {
                if dbg { markhor_core::log("markhor-wm", &format!("FRAME_SKIP win={:#x} override-redirect", win)); }
                return;
            }
        }
        // Skip dock/desktop/notification windows by type.
        let types = markhor_x11::get_cardinals(&self.conn, win, self.atoms.net_wm_window_type);
        let skip_types = [
            self.atoms.net_wm_window_type_dock,
            self.atoms.net_wm_window_type_desktop,
            self.atoms.net_wm_window_type_notification,
        ];
        if types.iter().any(|t| skip_types.contains(t)) {
            // Unframed, but still MAP it: returning without
            // mapping silently swallowed the MapRequest, so a
            // foreign dock-type window (desktop pet, conky)
            // never appeared at all (r300fix2 item 9: Mochi
            // as a dock-type window was invisible). First-party
            // panel/Dock/widgets are override-redirect and
            // never reach here.
            if dbg { markhor_core::log("markhor-wm", &format!("FRAME_SKIP win={:#x} skip-type types={:?} (mapped unframed)", win, types)); }
            let _ = self.conn.map_window(win);
            let _ = self.conn.flush();
            return;
        }
        if dbg {
            markhor_core::log("markhor-wm", &format!("FRAME_OK win={:#x} geo={}x{}+{}+{}", win, geo.width, geo.height, geo.x, geo.y));
        }
        // CSD? Read _MOTIF_WM_HINTS before any geometry:
        // decorations=none -> no WM titlebar at all.
        let csd = self.window_csd(win);
        if csd {
            println!("WM_CSD win={:#x} motif-decorations-none (app titlebar only)", win);
            markhor_core::log("markhor-wm", &format!("WM_CSD win={:#x}", win));
        }
        let gtk_extents = if csd { self.window_gtk_extents(win) } else { (0, 0, 0, 0) };
        if gtk_extents != (0, 0, 0, 0) {
            println!("WM_CSD_EXTENTS win={:#x} l={} r={} t={} b={}",
                     win, gtk_extents.0, gtk_extents.1, gtk_extents.2, gtk_extents.3);
        }
        let tb = if csd { 0 } else { self.titlebar() };
        let (mut x, mut y, mut w, mut h) = (
            geo.x as i32,
            geo.y as i32,
            geo.width as u32,
            geo.height as u32,
        );
        // Size hints (ICCCM).
        let (mut min_w, mut min_h, mut max_w, mut max_h) = (1u32, 1u32, u32::MAX, u32::MAX);
        if let Ok(cookie) = self.conn.get_property(false, win, AtomEnum::WM_NORMAL_HINTS, AtomEnum::WM_SIZE_HINTS, 0, 18) {
            if let Ok(reply) = cookie.reply() {
                if let Some(vals) = reply.value32() {
                    let v: Vec<u32> = vals.collect();
                    if v.len() >= 17 {
                        let flags = v[0];
                        if flags & 16 != 0 {
                            // PMinSize
                            min_w = v[5].max(1);
                            min_h = v[6].max(1);
                        }
                        if flags & 32 != 0 {
                            // PMaxSize
                            max_w = if v[7] == 0 { u32::MAX } else { v[7] };
                            max_h = if v[8] == 0 { u32::MAX } else { v[8] };
                        }
                    }
                }
            }
        }
        let (instance, class) = {
            let (instance, class) = markhor_x11::window_class(&self.conn, win);
            let class = if class.is_empty() { instance.clone() } else { class };
            (instance, class)
        };
        // Saved size/position per app (2026-12-19): restored
        // unless the app asked for an explicit geometry
        // (proof scripts / env override) or the app is already
        // open (a second window cascades instead of stacking
        // exactly on the first).
        let explicit = self.conn.intern_atom(true, b"_MARKHOR_EXPLICIT_GEOMETRY").ok()
            .and_then(|c| c.reply().ok()).map(|r| r.atom)
            .filter(|a| *a != 0)
            .map(|a| !markhor_x11::get_cardinals(&self.conn, win, a).is_empty())
            .unwrap_or(false);
        if !explicit && !self.clients.values().any(|c| c.class == class && !class.is_empty()) {
            if let Some(r) = self.saved_geo.get(&class).copied() {
                (x, y, w, h) = r;
                println!("WM_GEO_RESTORED class={} {}x{}+{}+{}", class, w, h, x, y);
            }
        }
        if x == 0 && y == 0 {
            // R168: cascade around the work-area centre
            // (fixed top-left stranded windows on ultrawide).
            let n = self.clients.len() as i32;
            (x, y) = wmcore::cascade_pos(self.workarea(), w, h, tb, n);
        }
        // Clamp the whole frame inside the workarea.  The cascade
        // walks down-right without bound, so a large window
        // (Firefox 1152x720 as the 4th window) landed with its SE
        // corner off-screen (frame 1152x748 at 144,120 on 1280x800)
        // and edge/corner resize became unreachable from the pointer
        // (daily-driver step 4: SE drag 1152 -> 1152).  macOS never
        // places a window partly off-screen.
        (x, y, w, h) = wmcore::clamp_rect((x, y, w, h), min_w, min_h, max_w, max_h, self.workarea(), tb);
        // Item L: the frame MUST be a depth-32 ARGB window
        // (border_pixel/background_pixel 0 come with the helper).
        // It used to be a depth-24 CopyFromParent window: the
        // titlebar surface's transparent corners were presented
        // with the alpha dropped, so every framed window showed
        // opaque BLACK corners on the owner's display.
        // v0.0.151: opaque surface background pixel. The client
        // covers the frame interior and the titlebar draw
        // covers the strip, so transparency there bought
        // nothing — except a full-window black rect between a
        // client's death and the frame's destruction on the
        // comp-off path (measured 57% black frame on app
        // close), and black expose before the first titlebar
        // present. Corners stay correct: compositor mask
        // comp-on, bounding shape comp-off.
        let frame = match markhor_x11::create_argb_window_bg(
            &self.conn,
            self.screen,
            self.root,
            x as i16,
            (y - tb) as i16,
            w as u16,
            (h as i32 + tb) as u16,
            self.visual,
            self.colormap,
            EventMask::SUBSTRUCTURE_REDIRECT
                | EventMask::SUBSTRUCTURE_NOTIFY
                | EventMask::BUTTON_PRESS
                | EventMask::BUTTON_RELEASE
                | EventMask::POINTER_MOTION
                | EventMask::EXPOSURE
                | EventMask::ENTER_WINDOW
                | EventMask::LEAVE_WINDOW,
            false,
            // CSD: transparent — GTK's own shadow/rounded
            // corners are alpha in the client, and an opaque
            // frame behind them would be a surface-coloured
            // rectangle (compositor on).
            if csd { 0 } else { 0xff00_0000 | self.theme.theme.colors.surface_pixel() },
        ) {
            Ok(f) => f,
            Err(_) => return,
        };
        // v0.0.15: corner grips (see Client::grips). Created
        // unmapped; sync_grips positions/shapes/maps them when
        // the comp-off rounded frame is visible.
        let mut grips = [0u32; 4];
        for (i, zone) in [Zone::NW, Zone::NE, Zone::SW, Zone::SE].iter().enumerate() {
            if let Ok(g) = self.conn.generate_id() {
                // 2026-12-19: INPUT-ONLY. The old background-None
                // InputOutput grip retained the pixels beneath
                // it at map time, so anything that changed under
                // a corner afterwards (another window moving,
                // wallpaper, a video) left a stale — often
                // black — triangle sitting on the corner. An
                // input-only window has no pixels at all.
                let aux = CreateWindowAux::new()
                    .override_redirect(1)
                    .event_mask(
                        EventMask::BUTTON_PRESS
                            | EventMask::BUTTON_RELEASE
                            | EventMask::POINTER_MOTION
                            | EventMask::ENTER_WINDOW,
                    );
                if self
                    .conn
                    .create_window(0, g, self.root, 0, 0, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &aux)
                    .is_ok()
                {
                    grips[i] = g;
                    self.grip_of.insert(g, (win, *zone));
                    let name = self.zone_cursor(*zone);
                    let size = self.theme.theme.cursor_size;
                    self.cursors.apply(&self.conn, g, name, size as u32, &self.atoms);
                }
            }
        }
        let title = markhor_x11::window_title(&self.conn, win, &self.atoms);
        // Click-to-focus WITHOUT a passive grab: the WM additionally
        // selects ButtonPress on the client window. X delivers the
        // event to every selecting client, so the app keeps its own
        // copy and the WM gets one for focus/raise. (The dwm-style
        // SYNC grab + ReplayPointer was proven broken under this
        // Xvfb's Composite overlay: the replayed press never reached
        // the app — see STATUS.md. The isolated probe in
        // crates/markhor-x11/examples/grabprobe.rs reproduces both the
        // working no-compositor case and the broken overlay case.)
        let _ = self.conn.change_window_attributes(
            win,
            &ChangeWindowAttributesAux::new().event_mask(
                EventMask::STRUCTURE_NOTIFY
                    | EventMask::PROPERTY_CHANGE
                    | EventMask::FOCUS_CHANGE
                    | EventMask::BUTTON_PRESS
                    | EventMask::BUTTON_RELEASE
                    | EventMask::POINTER_MOTION,
            ),
        );
        // v0.0.41: the request above can fail wholesale with
        // BadAccess (ButtonPress is exclusive and the app owns
        // it — see below), which silently dropped the
        // PropertyChange selection too: client title changes
        // never reached the WM and the titlebar kept the stale
        // title. Select PropertyChange on its own (it is not
        // exclusive) so WM_NAME/_NET_WM_NAME updates repaint
        // the title node.
        let _ = self.conn.change_window_attributes(
            win,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        );
        // ButtonPress selection alone does NOT give the WM a copy of
        // client presses: ButtonPress is an exclusive event — the app
        // selects it on its own window, so the WM's selection is
        // refused (BadAccess) and presses never reach the WM (found
        // by scripts/drag-proof.sh: frame/titlebar presses arrived,
        // client edge presses did not; click-to-focus between apps
        // had silently never worked through this path).  The working
        // mechanism is a passive AnyButton grab with SYNC pointer
        // mode: the press is frozen and delivered to the WM first;
        // the WM then either REPLAYS it to the app (ordinary interior
        // press — the app receives the full gesture as if ungrabbed)
        // or keeps it (edge/corner press — a WM resize drag, pointer
        // released to ASYNC so motion flows to the WM).  Both ASYNC
        // variants were measured broken here: with owner_events true
        // or false the app received NO ButtonPress at all (xev log),
        // so app-internal drags (Settings/Files dividers) silently
        // died — found by scripts/drag-proof.sh.
        // The grab's event mask decides what the WM receives while
        // the grab is active: without POINTER_MOTION the WM saw the
        // press (and set the resize cursor) but never the drag
        // motion, so client-edge resizes silently did nothing.
        let _ = self.conn.grab_button(
            false,
            win,
            EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION,
            GrabMode::SYNC,
            GrabMode::ASYNC,
            0u32,
            0u32,
            x11rb::protocol::xproto::ButtonIndex::ANY,
            ModMask::ANY,
        );
        // v0.0.151: theme-surface background pixel on depth-24
        // clients — exposed areas (map before first draw,
        // resize growth, uncover) fill with the surface colour
        // instead of undefined white/black on the comp-off/RDP
        // path. Depth-32 clients keep their alpha semantics.
        if geo.depth == 24 {
            markhor_x11::set_background_pixel(&self.conn, win, self.theme.theme.colors.surface_pixel());
        }
        // S1-010: reparenting a MAPPED survivor into an unmapped
        // frame fires UnmapNotify; unignored, the event loop read
        // it as "client withdrew" and destroyed frame+client.
        if was_mapped { self.ignore_unmap.insert(win); }
        let _ = self.conn.reparent_window(win, frame, 0, tb as i16);
        // v0.0.164: apply the work-area-clamped size to the
        // client itself. The clamp above shrank only the
        // frame record: on a 1280x720 screen Reminders kept
        // its 620 px client height inside a 572 px frame
        // interior, so its bottom (and the Add button) slid
        // under the Dock. layout() configures the client on
        // move/resize; manage time must do the same.
        let _ = self.conn.configure_window(
            win,
            &ConfigureWindowAux::new().x(0).y(tb).width(w).height(h),
        );
        let _ = self.conn.change_property32(
            PropMode::REPLACE,
            win,
            self.atoms.net_frame_extents,
            AtomEnum::CARDINAL,
            &[0, 0, tb as u32, 0],
        );
        let preset_desktop = markhor_x11::get_cardinals(&self.conn, win, self.atoms.net_wm_desktop)
            .first()
            .copied()
            .filter(|d| *d < self.desktops)
            .unwrap_or(self.current_desktop);
        markhor_x11::set_cardinal(&self.conn, win, self.atoms.net_wm_desktop, &[preset_desktop]);
        // Audit 2026-12-20: honour INITIAL _NET_WM_STATE
        // (fullscreen/above/maximised were wiped by set_wm_state),
        // WM_TRANSIENT_FOR, and utility type (= above).
        let init_states = markhor_x11::get_cardinals(&self.conn, win, self.atoms.net_wm_state);
        let type_atom = |name: &[u8]| self.conn.intern_atom(true, name).ok()
            .and_then(|c| c.reply().ok()).map(|r| r.atom).unwrap_or(0);
        let utility = type_atom(b"_NET_WM_WINDOW_TYPE_UTILITY");
        let splash = type_atom(b"_NET_WM_WINDOW_TYPE_SPLASH");
        let toolbar = type_atom(b"_NET_WM_WINDOW_TYPE_TOOLBAR");
        let init_above = init_states.contains(&self.atoms.net_wm_state_above)
            || (utility != 0 && types.contains(&utility));
        // Background palette/splash/skip-taskbar: framed and
        // closable, but no focus steal and no Dock/task tile.
        let role = {
            let atom = type_atom(b"WM_WINDOW_ROLE");
            if atom != 0 {
                self.conn.get_property(false, win, atom, AtomEnum::ANY, 0, 64)
                    .ok().and_then(|c| c.reply().ok())
                    .map(|r| String::from_utf8_lossy(&r.value)
                        .trim_end_matches('\0').to_string())
                    .unwrap_or_default()
            } else { String::new() }
        };
        let tray_embed = {
            let atom = type_atom(b"_KDE_NET_WM_SYSTEM_TRAY_WINDOW_FOR");
            atom != 0 && self.conn.get_property(false, win, atom, AtomEnum::ANY, 0, 1)
                .ok().and_then(|c| c.reply().ok())
                .map(|r| r.type_ != 0).unwrap_or(false)
        };
        let indicator = wmcore::is_tray_embed_window(tray_embed)
            || wmcore::is_indicator_identity(&class, &instance, &role);
        let background = indicator || wmcore::is_background_window(
            splash != 0 && types.contains(&splash),
            utility != 0 && types.contains(&utility),
            toolbar != 0 && types.contains(&toolbar),
            init_states.contains(&self.atoms.net_wm_state_skip_taskbar),
        );
        let init_fs = init_states.contains(&self.atoms.net_wm_state_fullscreen);
        let init_max = !init_fs && (init_states.contains(&self.atoms.net_wm_state_maximized_horz)
            || init_states.contains(&self.atoms.net_wm_state_maximized_vert));
        let transient_for = markhor_x11::get_cardinals(&self.conn, win, self.atoms.wm_transient_for)
            .first().copied().filter(|w| *w != 0 && *w != win && *w != self.root);
        let modal = init_states.contains(&self.atoms.net_wm_state_modal);
        // R85: sync-request counter for resize pacing.
        let protocols = markhor_x11::get_cardinals(&self.conn, win, self.atoms.wm_protocols);
        let take_focus = protocols.contains(&self.atoms.wm_take_focus);
        let input_hint = {
            let atom = self.conn.intern_atom(true, b"WM_HINTS").ok()
                .and_then(|c| c.reply().ok()).map(|r| r.atom).unwrap_or(0);
            if atom != 0 {
                wmcore::wm_hints_input(&markhor_x11::get_cardinals(&self.conn, win, atom))
            } else { true }
        };
        let sync_counter = {
            if protocols.contains(&self.atoms.net_wm_sync_request) {
                markhor_x11::get_cardinals(&self.conn, win, self.atoms.net_wm_sync_request_counter)
                    .first().copied().unwrap_or(0)
            } else { 0 }
        };
        // R7: a transient dialog belongs to its parent's
        // Place, not whichever Place is current when it maps.
        let preset_desktop = transient_for
            .and_then(|parent| self.clients.get(&parent).map(|c| c.desktop))
            .unwrap_or(preset_desktop);
        markhor_x11::set_cardinal(&self.conn, win, self.atoms.net_wm_desktop, &[preset_desktop]);
        // S1-010: X save-set. Without it a WM crash DESTROYS
        // framed clients with their frames; with it the server
        // reparents them to root for the next WM to re-adopt.
        let _ = self.conn.change_save_set(SetMode::INSERT, win);
        let client = Client {
            win,
            frame,
            x,
            y,
            w,
            h,
            restore: wmcore::RestoreStack::default(),
            maximised: false,
            fullscreen: false,
            minimised: false,
            title,
            desktop: preset_desktop,
            min_w,
            min_h,
            max_w,
            max_h,
            grips,
            class,
            instance,
            csd, gtk_extents, above: init_above, transient_for, modal, tiled: None,
            background,
            indicator,
            input_hint, take_focus,
            sync_counter, sync_value: 0, sync_sent_at: None, sync_deferred: false,
        };
        self.set_wm_state(&client);
        self.frame_of.insert(frame, win);
        let on_current = preset_desktop == self.current_desktop;
        self.clients.insert(win, client.clone());
        // Item L follow-up (v0.0.14): the corner shapes were only
        // applied from layout() — i.e. after the first move/resize —
        // so a freshly mapped window showed black corner triangles
        // on the non-composited path until it was first dragged.
        // Apply them at manage time too.
        self.apply_corner_shapes(&client);
        self.stacking.retain(|w| *w != win);
        self.stacking.push(win);
        if !on_current {
            // R11: a window preset to another Place (its own
            // _NET_WM_DESKTOP, or a transient whose parent is
            // there) must stay there, unmapped, until the user
            // goes to it. The old code unmapped the frame and
            // then unconditionally mapped frame+client and
            // focus()ed it — and focus() switches Place — so
            // any app opening a window on another Place yanked
            // the user across, and a background palette preset
            // off-Place appeared on the current one.
            // switch_desktop maps frame+client on arrival.
            self.ignore_unmap.insert(win);
            let _ = self.conn.unmap_window(frame);
            println!("OFF_PLACE_WINDOW win={:#x} class={} place={} current={} (stays, no yank)",
                     win, client.class, preset_desktop, self.current_desktop);
            self.publish_clients();
        } else {
            let _ = self.conn.map_window(frame);
            let _ = self.conn.map_window(win);
            if background {
                // Map without stealing focus/active; the user
                // can still click it (click-to-focus is separate).
                println!("BACKGROUND_WINDOW win={:#x} class={} (no focus steal, no task tile)", win, client.class);
                self.publish_clients();
            } else {
                self.focus(win);
            }
        }
        // R115: hide on ANY Place — an indicator preset to
        // another desktop appeared as a task window when
        // the user switched there.
        if indicator {
            // Tray-only: never a visible task window on
            // login. It stays running (tray Activate /
            // _NET_ACTIVE_WINDOW restores via focus()).
            println!("INDICATOR_WINDOW_HIDDEN win={:#x} class={} instance={} (tray-only, no task window)",
                     win, client.class, client.instance);
            markhor_core::log("markhor-wm", &format!(
                "INDICATOR_WINDOW_HIDDEN win={:#x} class={} instance={}",
                win, client.class, client.instance));
            self.set_minimised_now(win, true);
        }
        self.sync_grips(win);
        self.draw_frame(win);
        self.publish_clients();
        // Raising a frame must not bury always-on-top overlays
        // (Markpad/Moonlight): re-raise any window carrying
        // _NET_WM_STATE_ABOVE so the veil stays above normal windows.
        self.raise_above_windows();
        if init_fs { self.set_fullscreen(win, true); }
        else if init_max { self.set_maximised(win, true); }
        if !on_current {
            // Fullscreen/maximise geometry applied above; the
            // frame must still not show on this Place.
            if self.anim.as_ref().map(|a| a.win) == Some(win) { self.anim = None; }
            self.ignore_unmap.insert(win);
            let _ = self.conn.unmap_window(frame);
        }
        self.grab_ctrl_q(win, &client.class);
        // Window open (2026-12-28 real-HW defect: animations
        // came from a corner, not the Dock icon): grow out of
        // the app's Dock icon rect — or a rect centred in the
        // Dock bar when it has no tile yet — to the final
        // frame. Covers first-party and foreign apps, comp-on
        // and comp-off. Small/utility/off-Place maps and
        // Reduce Motion (zero duration inside
        // start_geometry_anim) stay instant; intensity 0 also
        // disables it, as before.
        if on_current && !init_fs && !init_max && !client.above
            && client.w >= 200 && client.h >= 140
        {
            let m = &self.theme.metrics;
            if m.window_open_scale_delta * m.effective_intensity() > 0.001
                && m.animations_on() {
                let (icon, class, source) = self.dock_anim_rect(win);
                let from = (icon.0, icon.1,
                            icon.2.max(1) as u32, icon.3.max(1) as u32);
                println!("OPEN_ANIM class={} x={} y={} source={}",
                         class, icon.0 + icon.2 / 2, icon.1 + icon.3 / 2, source);
                self.start_geometry_anim(win, from, "open");
            }
        }
        let _ = self.conn.flush();
    }

    /// Re-raise every root child advertising _NET_WM_STATE_ABOVE
    /// (Markpad, Moonlight). Called after any frame raise.
    fn raise_above_windows(&self) {
        let Some(tree) = self.conn.query_tree(self.root).ok().and_then(|c| c.reply().ok()) else {
            return;
        };
        for w in tree.children {
            let Some(prop) = self
                .conn
                .get_property(false, w, self.atoms.net_wm_state, AtomEnum::ATOM, 0, 8)
                .ok()
                .and_then(|c| c.reply().ok())
            else {
                continue;
            };
            let above = prop
                .value32()
                .map(|mut vals| vals.any(|v| v == self.atoms.net_wm_state_above))
                .unwrap_or(false);
            if above {
                let _ = self.conn.configure_window(
                    w,
                    &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
                );
            }
        }
        // Framed _NET_WM_STATE_ABOVE/utility clients: their state
        // lives on the client, not the root-child frame, so the
        // scan above never saw them (S2-018).
        for w in &self.stacking {
            if let Some(c) = self.clients.get(w) {
                if c.above && !c.minimised && c.desktop == self.current_desktop {
                    let _ = self.conn.configure_window(c.frame, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
                }
            }
        }
        // r300fix batch1 (owner hardware verdict: Player
        // fullscreen was not true fullscreen — the top
        // panel stayed visible): a fullscreen client on
        // this Place covers the shell bars. The shell
        // raise below is skipped while one is up and the
        // fullscreen frame is raised over panel/Dock
        // instead (Dock still self-hides/reveals on its
        // edge; Markpad-class ABOVE windows raised above
        // stay reachable, dialogs below stay topmost).
        let fullscreen_frames: Vec<Window> = self.stacking.iter()
            .filter_map(|w| self.clients.get(w))
            .filter(|c| c.fullscreen && !c.minimised
                && c.desktop == self.current_desktop)
            .map(|c| c.frame)
            .collect();
        if fullscreen_frames.is_empty() {
        if let Ok(tree) = self.conn.query_tree(self.root) {
            if let Ok(reply) = tree.reply() {
                for w in reply.children {
                    if self.clients.contains_key(&w)
                        || self.frame_of.contains_key(&w)
                        || w == self.desktop_win
                    {
                        continue;
                    }
                    let types = markhor_x11::get_cardinals(
                        &self.conn, w, self.atoms.net_wm_window_type);
                    if types.contains(&self.atoms.net_wm_window_type_dock) {
                        let _ = self.conn.configure_window(
                            w, &ConfigureWindowAux::new()
                                .stack_mode(StackMode::ABOVE));
                    }
                }
            }
        }
        }
        for frame in fullscreen_frames {
            let _ = self.conn.configure_window(
                frame, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
        }
        if let Some(w) = self.confirm_logout {
            let _ = self.conn.configure_window(w, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
        }
        if let Some((w, _, _)) = self.force_quit_dialog {
            let _ = self.conn.configure_window(w, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
        }
    }

    /// S15-019: Ctrl+Q quit for first-party apps only, grabbed
    /// on the client window itself (foreign apps/terminals keep
    /// their own Ctrl+Q). WM_DELETE = the app's clean exit path.
    fn grab_ctrl_q(&mut self, win: Window, class: &str) {
        let (instance, _) = markhor_x11::window_class(&self.conn, win);
        if !first_party(class, &instance) { return; }
        if self.kb_keymap.is_empty() { self.load_keymap(); }
        if let Some(code) = self.keycode_for('q' as u32) {
            for extra in [0u16, self.mod_masks.2, u16::from(ModMask::LOCK), self.mod_masks.2 | u16::from(ModMask::LOCK)] {
                let _ = self.conn.grab_key(true, win, (4u16 | extra).into(), code, GrabMode::ASYNC, GrabMode::ASYNC);
            }
        }
    }

    fn unframe(&mut self, win: Window) {
        self.close_refused.remove(&win);
        if self.pending_close.map(|pc| pc.win) == Some(win) {
            self.pending_close = None;
        }
        if self.force_quit_dialog.as_ref().map(|d| d.1) == Some(win) {
            self.close_force_quit_dialog();
        }
        self.frame_scenes.remove(&win);
        self.frame_forced_at.remove(&win);
        self.frame_last_size.remove(&win);
        if self.traffic_hover == Some(win) {
            self.traffic_hover = None;
        }
        self.anim_snaps.remove(&win);
        if let Some(c) = self.clients.remove(&win) {
            self.frame_of.remove(&c.frame);
            for g in c.grips {
                if g != 0 {
                    self.grip_of.remove(&g);
                    let _ = self.conn.destroy_window(g);
                }
            }
            self.stacking.retain(|w| *w != win);
            // Never take a live client down with its frame.
            if markhor_x11::geometry(&self.conn, win).is_some() {
                let _ = self.conn.reparent_window(win, self.root, c.x as i16, c.y as i16);
            }
            let _ = self.conn.destroy_window(c.frame);
            if self.active == Some(win) {
                self.active = None;
                // R7: closing a dialog returns focus to its
                // parent when the parent is still here.
                let parent = c.transient_for.filter(|parent| {
                    self.clients.get(parent)
                        .map(|pc| pc.desktop == self.current_desktop && !pc.minimised)
                        .unwrap_or(false)
                });
                match parent {
                    Some(parent) => self.focus(parent),
                    None => self.focus_fallback("last-client-closed"),
                }
            }
            self.publish_clients();
        }
    }

    /// 2026-12-19 audit blocker: shortcuts dead at fresh
    /// login. Root cause, proven live: when input focus is
    /// None (what a dead greeter window, a torn-down previous
    /// session, or the last client dying leaves behind), the
    /// X server never activates passive key grabs on the
    /// root — Super+Space simply does not exist until some
    /// window takes focus, and a left click on the desktop
    /// did not take it either. The WM therefore OWNS the
    /// no-client focus: the desktop window is focused at
    /// startup and whenever the last client goes away, and a
    /// 1 s heal reclaims focus if it is ever None again
    /// (any shell surface dying while focused).
    fn focus_desktop(&self, why: &str) {
        let win = if self.desktop_win != 0 { self.desktop_win } else { self.root };
        let _ = self.conn.set_input_focus(InputFocus::PARENT, win, Time::CURRENT_TIME);
        println!("FOCUS_DESKTOP why={} win={:#x}", why, win);
        let _ = self.conn.flush();
    }

    /// Focus the topmost usable client of the current Place,
    /// else the desktop. Never leaves focus None, never
    /// un-minimises or yanks in a window from another Place
    /// just because it was last in the stacking order.
    fn focus_fallback(&mut self, why: &str) {
        let n = self.current_desktop;
        let target = self.stacking.iter().rev().find(|w| {
            self.clients.get(w)
                .map(|c| c.desktop == n && !c.minimised && !c.background)
                .unwrap_or(false)
        }).copied();
        match target {
            Some(t) => self.focus(t),
            None => {
                self.active = None;
                markhor_x11::set_window_list(&self.conn, self.root, self.atoms.net_active_window, &[0]);
                self.focus_desktop(why);
            }
        }
    }

    /// Topmost modal transient of `win`, if any (R7).
    fn modal_child(&self, win: Window) -> Option<Window> {
        self.stacking.iter().rev().copied().find(|w| {
            self.clients.get(w).map(|c| c.modal
                && c.transient_for == Some(win) && !c.minimised).unwrap_or(false)
        })
    }

    fn focus(&mut self, win: Window) {
        // R7 modal redirect: the parent of a modal dialog
        // cannot take focus (click, Dock, alt-tab, EWMH
        // activation all land here). R11: iterative with a
        // visited set — WM_TRANSIENT_FOR is client-supplied,
        // so a modal cycle (A transient-for B, B for A) made
        // the old recursion overflow the stack and kill the WM.
        let redirected = wmcore::modal_chain_target(win, |w| self.modal_child(w));
        if redirected != win {
            println!("FOCUS_MODAL_REDIRECT parent={:#x} dialog={:#x}", win, redirected);
        }
        let win = redirected;
        let Some(c) = self.clients.get(&win).cloned() else { return };
        // R7: activating a window on another Place switches
        // to it (foreign single-instance activation, Dock,
        // _NET_ACTIVE_WINDOW). Previously input focus was
        // set on the unmapped frame and keys went nowhere.
        if c.desktop != self.current_desktop {
            self.switch_desktop(c.desktop);
            // switch_desktop focused that Place's top window;
            // fall through to focus the requested one.
            let Some(c) = self.clients.get(&win).cloned() else { return };
            if c.desktop != self.current_desktop { return; }
        }
        let Some(c) = self.clients.get(&win).cloned() else { return };
        if c.minimised {
            self.set_minimised(win, false);
        }
        let old_active = self.active;
        self.active = Some(win);
        self.stacking.retain(|w| *w != win);
        self.stacking.push(win);
        let _ = self.conn.configure_window(
            c.frame,
            &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
        );
        // Raising a frame must not bury always-on-top overlays
        // (Markpad/Moonlight), even briefly: re-raise any window
        // carrying _NET_WM_STATE_ABOVE immediately after the
        // frame configure, before frame redraws/publishing can
        // present the frame over the veil.
        // S2-017: transient dialogs ride above their parent.
        let dialogs: Vec<Window> = self.stacking.iter().copied().filter(|w|
            self.clients.get(w).map(|c| c.transient_for == Some(win) && !c.minimised).unwrap_or(false)).collect();
        for d in &dialogs {
            self.stacking.retain(|w| w != d); self.stacking.push(*d);
            if let Some(dc) = self.clients.get(d) {
                let _ = self.conn.configure_window(dc.frame, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
            }
        }
        self.raise_above_windows();
        // 2026-12-30 owner (19): a restack that lands in the
        // same stacking slot may generate NO ConfigureNotify,
        // so nothing noted the repaint and the overlay kept
        // showing the OLD window's image over the newly
        // focused one (clicks landed, pixels lied — Chrome
        // tabs clickable, page stale). Note both frames
        // explicitly; paint is region-scoped to their boxes.
        if let Some(comp) = &mut self.comp {
            comp.note_window(c.frame);
            if let Some(old) = old_active.filter(|o| *o != win) {
                if let Some(oc) = self.clients.get(&old) {
                    comp.note_window(oc.frame);
                }
            }
            comp.dirty = true;
        }
        match wmcore::focus_delivery(c.input_hint, c.take_focus) {
            wmcore::FocusDelivery::SetFocus => {
                let _ = self.conn.set_input_focus(InputFocus::PARENT, win, Time::CURRENT_TIME);
            }
            wmcore::FocusDelivery::TakeFocusMsg => {
                let ev = ClientMessageEvent::new(32, win, self.atoms.wm_protocols,
                    [self.atoms.wm_take_focus, 0, 0, 0, 0]);
                let _ = self.conn.send_event(false, win, EventMask::NO_EVENT, ev);
            }
            wmcore::FocusDelivery::RaiseOnly => {
                // Keys stay where they were; only reclaim a
                // dead None focus so passive grabs keep working.
                let dead = self.conn.get_input_focus().ok()
                    .and_then(|ck| ck.reply().ok())
                    .map(|r| r.focus == 0).unwrap_or(false);
                if dead { self.focus_desktop("raise-only-active"); }
            }
        }
        // Redraw old + new frames only (the comment always
        // said this; the code redrew EVERY frame on every
        // focus change).
        if let Some(old) = old_active.filter(|o| *o != win) {
            self.draw_frame(old);
        }
        self.draw_frame(win);
        self.publish_clients();
        // Restack/refresh every grip: the raised frame changed
        // what lies beneath other windows' corner triangles.
        self.sync_all_grips();
        let _ = self.conn.flush();
        // Batch 3: Stage Manager grouping follows focus.
        if self.stage_manager {
            self.stage_apply(win);
        }
    }

    /// Batch 3 Stage Manager: `focused` takes the stage —
    /// restore its app's stage-hidden windows, minimise
    /// other apps' visible windows on the desktop.
    fn stage_apply(&mut self, focused: Window) {
        if !self.stage_manager {
            return;
        }
        let windows: Vec<wmcore::StageWindow> = self.clients.values().map(|c| wmcore::StageWindow {
            id: c.win,
            class: if c.class.is_empty() { c.instance.clone() } else { c.class.clone() },
            desktop: c.desktop,
            minimised: c.minimised,
            above: c.above,
            exempt: c.fullscreen || c.background || c.modal
                || c.transient_for.is_some(),
        }).collect();
        // R24: prune stage-hidden entries that closed or
        // were manually restored since — switching Stage
        // Manager off must not resurrect windows the user
        // has since taken back (R11 show-desktop shape).
        self.stage_hidden.retain(|w| windows.iter()
            .any(|sw| sw.id == *w && sw.minimised));
        let focused_class = windows.iter().find(|w| w.id == focused).map(|w| w.class.clone());
        // Restore this app's previously stage-hidden windows.
        let restore: Vec<Window> = self.stage_hidden.iter().copied()
            .filter(|w| windows.iter().any(|sw| sw.id == *w && Some(&sw.class) == focused_class.as_ref()))
            .collect();
        for w in &restore {
            self.set_minimised(*w, false);
        }
        self.stage_hidden.retain(|w| !restore.contains(w));
        for w in wmcore::stage_hide_set(&windows, focused) {
            if !self.stage_hidden.contains(&w) {
                self.stage_hidden.push(w);
            }
            self.set_minimised(w, true);
        }
        println!("WM_STAGE focused={:#x} hidden={}", focused, self.stage_hidden.len());
    }

    fn set_stage_manager(&mut self, on: bool) {
        self.stage_manager = on;
        let path = markhor_core::config_file("wm.toml");
        let mut v = markhor_core::read_toml_json(&path);
        if let Some(obj) = v.as_object_mut() {
            obj.insert("stage_manager".into(), serde_json::json!(on));
        }
        let _ = markhor_core::write_toml_json(&path, &v);
        if on {
            if let Some(w) = self.active {
                self.stage_apply(w);
            }
        } else {
            // Switching off restores everything it hid.
            let hidden = std::mem::take(&mut self.stage_hidden);
            for w in hidden {
                self.set_minimised(w, false);
            }
        }
        println!("WM_STAGE_MANAGER on={}", on);
    }

    fn draw_frame(&mut self, win: Window) {
        self.draw_frame_inner(win, false);
    }

    /// Re-present the visible frame strips even when no node
    /// changed (Map/Configure/Expose/layout: the server may
    /// have replaced the frame's backing pixmap, so cached
    /// pixels must land in the final one — the pre-scene code
    /// redrew unconditionally on those paths for exactly this
    /// reason). Rasters stay cached; only the present repeats.
    fn draw_frame_forced(&mut self, win: Window) {
        self.frame_forced_at.insert(win, std::time::Instant::now());
        self.draw_frame_inner(win, true);
    }

    /// v0.0.41 retained-scene titlebar. Nodes: 1 titlebar
    /// background + hairline + top perimeter, 2 traffic-light
    /// cluster, 3 centred title (bounds hug the measured text,
    /// centred, so a title/focus change damages only the text
    /// strip), 4/5 side perimeter columns, 6 bottom perimeter
    /// strip. Focus change repaints 2+3 on the old and new
    /// frames and presents 0 on every other frame (focus()
    /// still calls draw_frame for all); traffic hover repaints
    /// node 2 only; a title change node 3 only; unchanged
    /// frames paint/present 0. Present is clipped to the
    /// visible regions (titlebar strip, bottom strip, side
    /// columns — the v0.0.28 strip present) via
    /// Scene::frame_clipped, comp-off AND comp-on (v0.0.58:
    /// comp-on used to present the whole frame on every
    /// forced present because "alpha must clear everywhere" —
    /// but the interior is covered by the client composite,
    /// and its transparent pixels only need clearing where
    /// they are NEW: the first present at a size larger than
    /// any before. A resize drag forced a whole-frame
    /// present per ConfigureNotify burst step, ~0.8 Mpx a
    /// step, the largest single share of the comp-on resize
    /// presented-Mpx variance). Named delta: title text grayscale
    /// AA on its transparent retained raster (as Settings
    /// v0.0.40). All geometry from theme tokens.
    fn draw_frame_inner(&mut self, win: Window, force_present: bool) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let Some(c) = self.clients.get(&win).cloned() else { return };
        if c.csd || c.fullscreen { return; } // CSD/fullscreen: no WM strip
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let gen = self.theme.generation;
        let tb = self.titlebar();
        let (w, fh) = match self.frame_draw_size {
            Some((dw, w, h)) if dw == win => (w as i32, h as i32),
            _ => (c.w as i32, c.h as i32 + tb),
        };
        if w <= 0 || tb <= 0 || fh <= tb {
            return;
        }
        let active = self.active == Some(win);
        let glyphs = self.traffic_hover == Some(win);
        let square = (c.maximised || c.fullscreen) && self.frame_draw_size.map(|d| d.0) != Some(win);
        let comp_off = self.comp.is_none();
        let r = (m.window_radius.ceil() as i32).max(1);
        // Title node bounds: measured text width + spacing_md
        // padding each side, centred, clamped between the
        // symmetric traffic-light cluster insets (v0.0.131:
        // was clamped only to the frame width, so a long
        // title's ink ran under the traffic lights).
        let cluster_w = traffic_cluster_w(&m).clamp(1, w);
        let text_w = match self.frame_title_w.get(&win) {
            Some((title, g, tw)) if *title == c.title && *g == gen => *tw,
            _ => {
                let surf = markhor_render::new_surface(4, 4);
                let ctx = cairo::Context::new(&surf).unwrap();
                let (tw, _) = markhor_render::text_size(
                    &ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, &c.title,
                );
                let tw = tw.ceil() as i32;
                self.frame_title_w.insert(win, (c.title.clone(), gen, tw));
                tw
            }
        };
        let (title_x, title_w) =
            frame_title_geometry(w, text_w, cluster_w, m.spacing_md);
        {
            let log = format!(
                "text_w={} title_x={} title_w={} cluster_w={} w={} title_chars={}",
                text_w,
                title_x,
                title_w,
                cluster_w,
                w,
                c.title.chars().count()
            );
            if self.frame_title_log.insert(log.clone()) {
                println!("FRAME_TITLE {}", log);
            }
        }
        let ver = |tag: &str, extra: &dyn Fn(&mut VersionBuilder)| -> u64 {
            let mut v = VersionBuilder::new();
            v.str(tag).u64(gen).str(&t.mode).bool(square);
            extra(&mut v);
            v.finish()
        };
        let specs = vec![
            NodeSpec::new(1, Bounds::new(0, 0, w, tb + 1), ver("frame-bg", &|_| {})),
            NodeSpec::new(
                2,
                Bounds::new(if m.window_controls_side == "right" { (w - cluster_w).max(0) } else { 0 }, 0, cluster_w, tb),
                ver("frame-traffic", &|v: &mut VersionBuilder| {
                    v.bool(active).bool(glyphs)
                        .str(&m.window_controls_side)
                        .str(&m.window_controls_style)
                        .str(&m.window_controls_order)
                        .str(&m.window_control_close_color)
                        .str(&m.window_control_min_color)
                        .str(&m.window_control_max_color);
                }),
            ),
            NodeSpec::new(
                3,
                Bounds::new(title_x, 0, title_w, tb),
                ver("frame-title", &|v: &mut VersionBuilder| {
                    v.bool(active).str(&c.title);
                }),
            ),
            NodeSpec::new(4, Bounds::new(0, tb + 1, 1, (fh - tb - 1).max(1)), ver("frame-perim", &|_| {})),
            NodeSpec::new(5, Bounds::new(w - 1, tb + 1, 1, (fh - tb - 1).max(1)), ver("frame-perim", &|_| {})),
            NodeSpec::new(
                6,
                Bounds::new(1, fh - r - 1, (w - 2).max(1), r + 1),
                ver("frame-perim", &|_| {}),
            ),
        ];
        let title = c.title.clone();
        let painter = &mut |id, ctx: &cairo::Context, _nw, _nh| {
            // Item L: nodes start transparent; only the titlebar
            // and the 1 px rounded perimeter are painted, so the
            // frame's corners carry alpha 0 — the compositor
            // (and, with the bounding shapes, the bare server)
            // shows the desktop through them instead of black.
            match id {
                1 => {
                    let base = t.colors.c(&t.colors.surface);
                    if square || comp_off {
                        // Comp-off the frame is depth-24 and the
                        // bounding SHAPE cuts the corners: paint
                        // opaque, unclipped. The translucent
                        // gradient over a transparent node was
                        // premultiplied toward black and its AA
                        // clip fringe showed as a dark/black
                        // corner edge (2026-12-19).
                        markhor_render::set(ctx, base.with_alpha(1.0));
                        ctx.rectangle(0.0, 0.0, w as f64, tb as f64);
                        let _ = ctx.fill();
                        if !square {
                            markhor_render::stroke_rounded(ctx, 0.0, 0.0, w as f64, fh as f64, m.window_radius, t.colors.c(&t.colors.border).with_alpha(1.0), 1.0);
                        }
                    } else {
                        ctx.save().unwrap();
                        markhor_render::rounded_rect(ctx, 0.0, 0.0, w as f64, tb as f64 + m.window_radius, m.window_radius);
                        let _ = ctx.clip();
                        markhor_render::vertical_gradient(ctx, 0.0, 0.0, w as f64, tb as f64, base.with_alpha(0.92), base.with_alpha(0.82));
                        ctx.restore().unwrap();
                        // Top perimeter (sides/bottom are nodes
                        // 4-6; the stroke is drawn whole and the
                        // node raster clips it, so no segment is
                        // ever double-painted).
                        markhor_render::stroke_rounded(ctx, 0.0, 0.0, w as f64, fh as f64, m.window_radius, t.colors.c(&t.colors.border).with_alpha(0.55), 1.0);
                    }
                    // Bottom hairline.
                    markhor_render::set(ctx, t.colors.c(&t.colors.border).with_alpha(0.6));
                    ctx.rectangle(0.0, tb as f64 - 1.0, w as f64, 1.0);
                    let _ = ctx.fill();
                }
                2 => {
                    let d = m.traffic_diameter as f64;
                    let cy = tb as f64 / 2.0;
                    let pick = |custom: &str, theme: &str| {
                        if custom.trim().is_empty() { t.colors.c(theme) } else { t.colors.c(custom.trim()) }
                    };
                    let cols = [
                        pick(&m.window_control_close_color, &t.colors.traffic_close),
                        pick(&m.window_control_min_color, &t.colors.traffic_min),
                        pick(&m.window_control_max_color, &t.colors.traffic_max),
                    ];
                    // Right side: minimise, maximise, close
                    // (close outermost); left: macOS order.
                    let order = window_controls_order(&m);
                    let square_btn = m.window_controls_style == "square";
                    let minimal_btn = m.window_controls_style == "minimal";
                    // v0.0.19: hovering ANY traffic light shows
                    // the glyphs on ALL three (drawn vectorially
                    // — no Apple assets); inactive windows keep
                    // grey dots.
                    for (slot, &i) in order.iter().enumerate() {
                        let cx = m.traffic_margin as f64 + d / 2.0
                            + slot as f64 * (d + m.traffic_gap as f64);
                        let col = if active {
                            cols[i]
                        } else {
                            // R222: inactive dim = disabled token.
                            t.colors.c(&t.colors.text_secondary)
                                .with_alpha(m.disabled_alpha)
                        };
                        markhor_render::set(ctx, col);
                        if square_btn {
                            markhor_render::fill_rounded(ctx, cx - d / 2.0, cy - d / 2.0, d, d, 3.0, col);
                        } else if minimal_btn {
                            ctx.set_line_width(1.5);
                            ctx.arc(cx, cy, d / 2.0 - 0.75, 0.0, std::f64::consts::TAU);
                            let _ = ctx.stroke();
                        } else {
                            ctx.arc(cx, cy, d / 2.0, 0.0, std::f64::consts::TAU);
                            let _ = ctx.fill();
                        }
                        if glyphs || square_btn {
                            let gr = d * 0.22;
                            let ink = if active {
                                Rgba(0.0, 0.0, 0.0, 0.55)
                            } else {
                                t.colors.c(&t.colors.text_secondary).with_alpha(0.8)
                            };
                            markhor_render::set(ctx, ink);
                            ctx.set_line_width((d * 0.11).max(1.0));
                            ctx.set_line_cap(cairo::LineCap::Round);
                            match i {
                                0 => {
                                    ctx.move_to(cx - gr, cy - gr);
                                    ctx.line_to(cx + gr, cy + gr);
                                    ctx.move_to(cx + gr, cy - gr);
                                    ctx.line_to(cx - gr, cy + gr);
                                }
                                1 => {
                                    ctx.move_to(cx - gr, cy);
                                    ctx.line_to(cx + gr, cy);
                                }
                                _ => {
                                    ctx.move_to(cx - gr, cy);
                                    ctx.line_to(cx + gr, cy);
                                    ctx.move_to(cx, cy - gr);
                                    ctx.line_to(cx, cy + gr);
                                }
                            }
                            let _ = ctx.stroke();
                        }
                    }
                }
                3 => {
                    let mut fo = cairo::FontOptions::new().unwrap();
                    fo.set_antialias(cairo::Antialias::Gray);
                    ctx.set_font_options(&fo);
                    let text_col = if active {
                        t.colors.c(&t.colors.text)
                    } else {
                        t.colors.c(&t.colors.text_secondary)
                    };
                    markhor_render::draw_text_box_vcenter(
                        ctx, 0.0, 0.0, title_w as f64, tb as f64,
                        &m.font_family, m.font_size, markhor_render::Weight::Semibold,
                        text_col, &title, true,
                    );
                }
                4 | 5 | 6 => {
                    if !square {
                        // Node-local: shift so the whole-frame
                        // stroke lands at frame coordinates; the
                        // raster clips to this strip/column.
                        let (ox, oy) = match id {
                            4 => (0, tb + 1),
                            5 => (w - 1, tb + 1),
                            _ => (1, fh - r - 1),
                        };
                        ctx.translate(-ox as f64, -oy as f64);
                        markhor_render::stroke_rounded(ctx, 0.0, 0.0, w as f64, fh as f64, m.window_radius, t.colors.c(&t.colors.border).with_alpha(0.55), 1.0);
                    }
                }
                _ => {}
            }
        };
        // v0.0.28 bare-server visible regions, and since
        // v0.0.58 the composited ones too: titlebar strip
        // (+1 hairline row), side columns between the strips,
        // bottom corner strip. Disjoint. Comp-on, the client
        // composites over the frame interior, so the only
        // interior pixels that can ever show are transparent
        // ones under a translucent client — those are cleared
        // by the first whole-frame present and by the exposed
        // strips when the frame grows past its previous size
        // (new backing area is undefined; retained area keeps
        // the cleared alpha). Shrink/same-size forced presents
        // (the resize-drag ConfigureNotify burst) present
        // strips only.
        let side_h = (fh - r - 1 - (tb + 1)).max(0);
        let mut regions: Vec<Bounds> = vec![
            Bounds::new(0, 0, w, tb + 1),
            Bounds::new(0, tb + 1, 1, side_h),
            Bounds::new(w - 1, tb + 1, 1, side_h),
            Bounds::new(1, fh - r - 1, (w - 2).max(1), r + 1),
        ];
        if self.comp.is_some() {
            match self.frame_last_size.get(&win).copied() {
                None => regions = vec![Bounds::new(0, 0, w, fh)],
                Some((ow, oh)) => {
                    if w > ow {
                        // Newly exposed right strip (below the
                        // titlebar strip, above the bottom one;
                        // disjoint from the side columns only
                        // when ow >= 2 — overlap would double-
                        // present a column, harmless but counted,
                        // so start after the old right column).
                        let x0 = ow.max(1);
                        if w - 1 > x0 {
                            regions.push(Bounds::new(x0, tb + 1, w - 1 - x0, side_h));
                        }
                    }
                    if fh > oh {
                        let y0 = oh.max(tb + 1);
                        let y1 = fh - r - 1;
                        if y1 > y0 {
                            regions.push(Bounds::new(1, y0, (w - 2).max(1), y1 - y0));
                        }
                    }
                }
            }
        }
        self.frame_last_size.insert(win, (w, fh));
        let conn = &self.conn;
        let scene = self.frame_scenes.entry(win).or_insert_with(markhor_render::scene::Scene::new);
        if force_present {
            scene.invalidate_present();
        }
        scene.frame_clipped(conn, c.frame, w, fh, &specs, painter, &regions);
    }

    fn layout(&mut self, win: Window) {
        // Never snap an animating window to its stored
        // (target) geometry: ConfigureRequest/theme/dock-cfg
        // layout calls mid-maximise were the jump/corner
        // defect. tick_anim layouts the settled frame itself
        // (after taking the Anim, so this guard passes then).
        if self.anim.as_ref().map(|a| a.win) == Some(win) {
            return;
        }
        if let Some(c) = self.clients.get(&win).cloned() {
            let tb = self.tb_for(&c);
            let _ = self.conn.configure_window(
                c.frame,
                &ConfigureWindowAux::new()
                    .x(c.x)
                    .y(c.y - tb)
                    .width(c.w)
                    .height(c.h + tb as u32),
            );
            let _ = self.conn.configure_window(
                c.win,
                &ConfigureWindowAux::new().x(0).y(tb).width(c.w).height(c.h),
            );
            self.apply_corner_shapes(&c);
            // Geometry may have replaced the frame's backing
            // pixmap: re-present the visible strips (comp-off)
            // / whole frame (comp-on), as the pre-scene layout
            // did on every call. Node rasters stay cached.
            self.draw_frame_forced(win);
            self.sync_grips(win);
            // Restack guarantee as focus():
            // raise_above_windows keeps the shell above
            // normal clients, and a true-fullscreen
            // frame above the shell (r300fix batch1).
            self.raise_above_windows();
            self.save_geo(&c);
            let _ = self.conn.flush();
        }
    }

    /// v0.0.28 drag fast path: configure geometry ONLY. The full
    /// layout() redraws the frame surface, reapplies corner
    /// shapes and resyncs grips — on EVERY motion event that was
    /// ~1.6 Mpx of PutImage per step of a window drag, which is
    /// exactly the stutter the owner reported over RDP. The
    /// titlebar content does not change while moving; corner
    /// shapes/grips are refreshed once on release (full layout).
    /// R85: has the client acked the last sync value
    /// (counter reached it), or is there nothing pending?
    fn sync_acked(&self, c: &Client) -> bool {
        if c.sync_counter == 0 || c.sync_sent_at.is_none() {
            return true;
        }
        use x11rb::protocol::sync::ConnectionExt as _;
        match self.conn.sync_query_counter(c.sync_counter) {
            Ok(cookie) => match cookie.reply() {
                Ok(r) => {
                    let v = ((r.counter_value.hi as u64) << 32) | r.counter_value.lo as u64;
                    v >= c.sync_value
                }
                Err(_) => true,
            },
            Err(_) => true,
        }
    }

    /// R85 loop tick: apply a deferred resize configure
    /// once the client acks, or after 50 ms regardless
    /// (a wedged client must never freeze the drag).
    fn sync_tick(&mut self) {
        let deferred: Vec<Window> = self.clients.values()
            .filter(|c| c.sync_deferred)
            .map(|c| c.win).collect();
        for win in deferred {
            let due = match self.clients.get(&win) {
                Some(c) => self.sync_acked(c)
                    || c.sync_sent_at.map(|at| at.elapsed().as_millis() >= 50).unwrap_or(true),
                None => false,
            };
            if due {
                if let Some(c) = self.clients.get_mut(&win) {
                    c.sync_deferred = false;
                    c.sync_sent_at = None;
                }
                self.layout_drag(win);
            }
        }
    }

    fn layout_drag(&mut self, win: Window) {
        // R85 sync pacing: during a resize drag of a
        // sync-capable client, do not queue another
        // configure until it acked the last paint (or
        // 50 ms passed). Latest geometry is already in
        // the Client record; sync_tick applies it.
        let resizing = matches!(&self.drag, Drag::Resize { win: w, .. } if *w == win);
        if resizing {
            if let Some(c) = self.clients.get(&win).cloned() {
                if c.sync_counter != 0 && !self.sync_acked(&c)
                    && c.sync_sent_at.map(|at| at.elapsed().as_millis() < 50).unwrap_or(false)
                {
                    if let Some(cc) = self.clients.get_mut(&win) {
                        cc.sync_deferred = true;
                    }
                    return;
                }
                if c.sync_counter != 0 {
                    let value = c.sync_value + 1;
                    let msg = x11rb::protocol::xproto::ClientMessageEvent {
                        response_type: x11rb::protocol::xproto::CLIENT_MESSAGE_EVENT,
                        format: 32,
                        sequence: 0,
                        window: win,
                        type_: self.atoms.wm_protocols,
                        data: [self.atoms.net_wm_sync_request, 0,
                               (value & 0xffff_ffff) as u32, (value >> 32) as u32, 0].into(),
                    };
                    let _ = self.conn.send_event(false, win, EventMask::NO_EVENT, msg);
                    if let Some(cc) = self.clients.get_mut(&win) {
                        cc.sync_value = value;
                        cc.sync_sent_at = Some(std::time::Instant::now());
                        cc.sync_deferred = false;
                    }
                    println!("WM_SYNC_REQUEST win={:#x} value={}", win, value);
                }
            }
        }
        if let Some(c) = self.clients.get(&win).cloned() {
            let tb = self.tb_for(&c);
            let _ = self.conn.configure_window(
                c.frame,
                &ConfigureWindowAux::new()
                    .x(c.x)
                    .y(c.y - tb)
                    .width(c.w)
                    .height(c.h + tb as u32),
            );
            let _ = self.conn.configure_window(
                c.win,
                &ConfigureWindowAux::new().x(0).y(tb).width(c.w).height(c.h),
            );
            // 2026-12-19: the corner shape follows the drag.
            // It used to keep the pre-drag size, so shrinking
            // exposed square black corners and growing was
            // clipped to the old silhouette until release.
            if !c.maximised && !c.fullscreen && !c.csd {
                self.shape_frame_rect(c.frame, c.w, c.h + tb as u32);
            }
            let _ = self.conn.flush();
        }
    }

    /// v0.0.15: position/shape/map (or hide) a client's corner
    /// grips. Visible only when the rounded frame silhouette is
    /// the bare-server one: compositor OFF (with the compositor
    /// on it masks corners itself and the client grab reaches
    /// the corner zone), not maximised/fullscreen (square
    /// corners need no grip), not minimised, on the current
    /// Space, and not mid minimise/restore animation.
    /// Every call unmaps first: a background-None grip retains
    /// the pixels beneath it at map time, so remapping is how
    /// its (invisible) content stays equal to what is beneath
    /// after moves, resizes, restacks and wallpaper changes.
    fn sync_grips(&self, win: Window) {
        use x11rb::protocol::shape::{self, SK, SO};
        let Some(c) = self.clients.get(&win).cloned() else { return };
        // During a move/resize drag of this window the pressed
        // grip holds the implicit pointer grab: unmapping it
        // would kill the grab and every later motion event.
        // Reposition only; the release handler syncs again with
        // the unmap/remap refresh at the final geometry.
        let dragging = match &self.drag {
            Drag::Move { win: w, .. } => *w == win,
            Drag::Resize { win: w, .. } => *w == win,
            Drag::None => false,
        };
        if !dragging {
            for g in c.grips {
                if g != 0 {
                    let _ = self.conn.unmap_window(g);
                }
            }
        }
        let r = self.theme.metrics.window_radius.ceil() as i32;
        let animating = self.anim.as_ref().map(|a| a.win) == Some(win);
        let visible = self.comp.is_none()
            && !c.maximised
            && !c.fullscreen
            && !c.minimised
            && c.desktop == self.current_desktop
            && !animating
            && r >= 2
            && c.w as i32 > 2 * r
            && !c.csd
            && c.h as i32 + self.tb_for(&c) > 2 * r;
        if !visible {
            let _ = self.conn.flush();
            return;
        }
        let tb = self.tb_for(&c);
        let (fx, fy, fw, fh) = (c.x, c.y - tb, c.w as i32, c.h as i32 + tb);
        // Triangle rows: complement of rounded_rects' inset for
        // this corner, so grip + frame bounding tile the corner
        // square with no gap and no overlap.
        let inset = |dy: i32| -> i32 {
            let d = (r - dy) as f64;
            let v = r as f64 - (r as f64 * r as f64 - d * d).max(0.0).sqrt();
            v.ceil() as i32
        };
        for (i, zone) in [Zone::NW, Zone::NE, Zone::SW, Zone::SE].iter().enumerate() {
            let g = c.grips[i];
            if g == 0 {
                continue;
            }
            let (gx, gy) = match zone {
                Zone::NW => (fx, fy),
                Zone::NE => (fx + fw - r, fy),
                Zone::SW => (fx, fy + fh - r),
                _ => (fx + fw - r, fy + fh - r),
            };
            let mut rects: Vec<Rectangle> = Vec::new();
            for dy in 0..r {
                let width = match zone {
                    Zone::NW | Zone::NE => inset(dy),
                    _ => inset(r - 1 - dy),
                };
                if width <= 0 {
                    continue;
                }
                let x = match zone {
                    Zone::NE | Zone::SE => r - width,
                    _ => 0,
                };
                if let Some(last) = rects.last_mut() {
                    let last: &mut Rectangle = last;
                    if last.x == x as i16
                        && last.width == width as u16
                        && last.y as i32 + last.height as i32 == dy
                    {
                        last.height += 1;
                        continue;
                    }
                }
                rects.push(Rectangle {
                    x: x as i16,
                    y: dy as i16,
                    width: width as u16,
                    height: 1,
                });
            }
            let _ = self.conn.configure_window(
                g,
                &ConfigureWindowAux::new()
                    .x(gx)
                    .y(gy)
                    .width(r as u32)
                    .height(r as u32)
                    .sibling(c.frame)
                    .stack_mode(StackMode::ABOVE),
            );
            let _ = shape::rectangles(&self.conn, SO::SET, SK::BOUNDING, ClipOrdering::UNSORTED, g, 0, 0, &rects);
            let _ = shape::rectangles(&self.conn, SO::SET, SK::INPUT, ClipOrdering::UNSORTED, g, 0, 0, &rects);
            if !dragging {
                let _ = self.conn.map_window(g);
            }
        }
        let _ = self.conn.flush();
    }

    fn sync_all_grips(&self) {
        let wins: Vec<Window> = self.clients.keys().copied().collect();
        for w in wins {
            self.sync_grips(w);
        }
    }

    /// Item L, non-composited path: an X Shape bounding region
    /// on the FRAME so the bare X server clips the whole framed
    /// window (the client is clipped by its parent's shape) to
    /// the same rounded silhouette the compositor masks to.
    /// Maximised/fullscreen windows are square: shapes reset.
    fn apply_corner_shapes(&self, c: &Client) {
        use x11rb::protocol::shape::{self, SK, SO};
        let tb = self.tb_for(c);
        if c.csd {
            // The app owns its silhouette (GTK shape/alpha);
            // never round it ourselves and never clear a
            // shape the client set.
            let _ = shape::mask(&self.conn, SO::SET, SK::BOUNDING, c.frame, 0, 0, 0u32);
            let _ = shape::mask(&self.conn, SO::SET, SK::INPUT, c.frame, 0, 0, 0u32);
            return;
        }
        // Shapes exist ONLY for the bare-server path. With the
        // compositor running, it masks the corners itself, and a
        // bounding shape would do active harm: a point outside
        // the parent's bounding shape can never be delivered to
        // the client inside it, so the 5 px corner resize zone
        // (which lives in the rounded cut) became unreachable
        // and corner drags silently did nothing (v0.0.14
        // daily-driver, Firefox + Calculator alike).
        if self.comp.is_some() {
            let _ = shape::mask(&self.conn, SO::SET, SK::BOUNDING, c.frame, 0, 0, 0u32);
            let _ = shape::mask(&self.conn, SO::SET, SK::BOUNDING, c.win, 0, 0, 0u32);
            return;
        }
        // Only the FRAME is shaped. The frame's INPUT shape is
        // reset to the full rectangle so its corner zones
        // (titlebar buttons, resize grips) keep receiving
        // presses the rounded silhouette would otherwise cut.
        // The CLIENT is deliberately left unshaped: its passive
        // SYNC grab (the resize mechanism for the E/S edges and
        // bottom corners, which live inside the client) stops
        // activating for presses in the corner triangles once
        // the client carries a rounded bounding shape — the
        // 5 px resize zone and the corner cut are the same
        // pixels (v0.0.14 daily-driver: corner resize died).
        // The client's square bottom corners are still clipped
        // visually, because a child window is clipped by its
        // parent's bounding shape.
        let frame_input = [Rectangle { x: 0, y: 0, width: c.w as u16, height: (c.h as i32 + tb) as u16 }];
        let _ = shape::rectangles(&self.conn, SO::SET, SK::INPUT, ClipOrdering::UNSORTED, c.frame, 0, 0, &frame_input);
        if c.maximised || c.fullscreen {
            let _ = shape::mask(&self.conn, SO::SET, SK::BOUNDING, c.frame, 0, 0, 0u32);
            let _ = shape::mask(&self.conn, SO::SET, SK::BOUNDING, c.win, 0, 0, 0u32);
            return;
        }
        let r = self.theme.metrics.window_radius.round() as i32;
        let frame_rects = rounded_rects(c.w as i32, c.h as i32 + tb, r, true, true);
        let _ = shape::rectangles(&self.conn, SO::SET, SK::BOUNDING, ClipOrdering::UNSORTED, c.frame, 0, 0, &frame_rects);
        // Un-shape the client in case an earlier layout in this
        // session shaped it (pre-fix builds did).
        let _ = shape::mask(&self.conn, SO::SET, SK::BOUNDING, c.win, 0, 0, 0u32);
    }

    fn set_maximised(&mut self, win: Window, on: bool) {
        let Some(mut c) = self.clients.get(&win).cloned() else { return };
        let from = (c.x, c.y - self.tb_for(&c), c.w, c.h + self.tb_for(&c) as u32);
        if c.fullscreen {
            return; // fullscreen wins; maximise request is a no-op
        }
        if on && !c.maximised {
            c.restore.enter_normal_state((c.x, c.y, c.w, c.h));
            (c.x, c.y, c.w, c.h) = self.maximised_rect(&c);
            c.maximised = true; c.tiled = None;
        } else if !on && c.maximised {
            if let Some((x, y, w, h)) = c.restore.exit_normal_state() {
                c.x = x;
                c.y = y;
                c.w = w;
                c.h = h;
            }
            c.maximised = false;
        } else {
            return;
        }
        self.set_wm_state(&c);
        self.clients.insert(win, c);
        // v0.1.4 stage 2: animated geometry (instant when
        // motion is off or another window is animating).
        if !self.start_geometry_anim(win, from, "maximise") {
            self.layout(win);
        }
    }

    /// r300fix batch1: TRUE fullscreen — the whole
    /// monitor, panel/Dock covered (raise_above_windows
    /// stacks the frame over the shell). Supersedes the
    /// r100fix1 below-panel geometry: the owner's r300
    /// hardware verdict is that fullscreen must be
    /// fullscreen (QuickTime/macOS behaviour).
    fn fullscreen_geometry(&self, c: &Client) -> (i32, i32, u32, u32) {
        let mon = self.monitor_for_client(c);
        wmcore::fullscreen_rect((mon.x, mon.y, mon.w, mon.h), (0, 0, 0))
    }

    fn set_fullscreen(&mut self, win: Window, on: bool) {
        let Some(mut c) = self.clients.get(&win).cloned() else { return };
        let from = (c.x, c.y - self.tb_for(&c), c.w, c.h + self.tb_for(&c) as u32);
        if on && !c.fullscreen {
            c.restore.enter_fullscreen((c.x, c.y, c.w, c.h));
            // True fullscreen (whole monitor). CSD shadow
            // margin offset so the visible window fills
            // the fullscreen rect exactly.
            let (fx, fy, fw, fh) = self.fullscreen_geometry(&c);
            let (el, er, et, eb) = if c.csd { c.gtk_extents } else { (0, 0, 0, 0) };
            c.x = fx - el; c.y = fy - et;
            c.w = (fw as i32 + el + er).max(1) as u32;
            c.h = (fh as i32 + et + eb).max(1) as u32; c.tiled = None;
            println!("FULLSCREEN_TRUE win={:#x} x={} y={} w={} h={}",
                     win, fx, fy, fw, fh);
            c.fullscreen = true;
        } else if !on && c.fullscreen {
            if let Some((x, y, w, h)) = c.restore.exit_fullscreen() {
                c.x = x;
                c.y = y;
                c.w = w;
                c.h = h;
            }
            c.fullscreen = false;
        } else {
            return;
        }
        self.set_wm_state(&c);
        self.clients.insert(win, c);
        // v0.1.4 stage 2: animated geometry (instant when
        // motion is off or another window is animating).
        if !self.start_geometry_anim(win, from, "fullscreen") {
            self.layout(win);
        }
    }

    /// Effective minimise/restore duration: the v0.0.19 split
    /// MotionKind::Minimise token (× animation_scale), or 0
    /// (instant) under Reduce Motion — Metrics::motion_ms owns
    /// both rules.
    /// v0.0.28: reduced-effects profile active? (Settings >
    /// Motion > Performance; auto = compositor off = the
    /// software/remote RDP path.)
    fn reduced(&self) -> bool {
        // 2026-12-19: measured slowness counts too. QEMU
        // virtio/qxl passes the DRI probe, so comp-on +
        // "full" profile ran on software rendering; once a
        // real paint misses the frame budget the reduced
        // profile (30 fps cap, paced drags, shorter motion)
        // is the honest one. An explicit Settings choice of
        // "full" still wins inside reduced_performance.
        self.theme.metrics.reduced_performance(self.comp.is_none() || self.governor.slow())
    }

    /// §3.7 spec duration for minimise/restore (genie
    /// 500/450, scale 350/320 at token defaults), scaled by
    /// the user's Minimise motion token; 0 under Reduce
    /// Motion stays instant.
    fn anim_duration_ms(&self, kind: &str, genie: bool) -> u64 {
        wmcore::spec_motion_ms(kind, genie,
            self.theme.metrics.motion_ms_perf(MotionKind::Minimise, self.reduced()),
            340).0
    }

    /// Dock icon rect for a window (2026-12-28: animations
    /// originate from the icon rect, not a corner/centre).
    /// Reads _MARKHOR_DOCK_ICON_RECTS published by markhor-dock
    /// (resting geometry, keyed by id/label/exec/entry/
    /// StartupWMClass/WM_CLASS/instance), falling back to the
    /// older _MARKHOR_DOCK_ICON_CENTERS payload. Identity
    /// resolution is normalised with a browser-family fallback
    /// (PWA window -> browser icon) in wmcore. Returns
    /// (rect, class) or None when the Dock has no tile.
    fn dock_icon_rect(&self, win: Window) -> Option<((i32, i32, i32, i32), String)> {
        let (instance, class) = markhor_x11::window_class(&self.conn, win);
        let key = if !class.is_empty() { class.clone() } else { instance.clone() };
        if key.is_empty() {
            return None;
        }
        let read = |name: &[u8]| -> Option<String> {
            let atom = self.conn.intern_atom(false, name).ok()?.reply().ok()?.atom;
            let reply = self.conn
                .get_property(false, self.root, atom, AtomEnum::ANY, 0, 16384)
                .ok()?.reply().ok()?;
            Some(String::from_utf8_lossy(&reply.value).into_owned())
        };
        if let Some(text) = read(b"_MARKHOR_DOCK_ICON_RECTS") {
            let rects = wmcore::parse_dock_icon_rects(&text);
            if let Some(r) = wmcore::dock_rect_for_identity(&rects, &instance, &class) {
                return Some((r, key));
            }
        }
        if let Some(text) = read(b"_MARKHOR_DOCK_ICON_CENTERS") {
            let rects = wmcore::parse_dock_icon_centres(
                &text, self.theme.metrics.dock_icon_size);
            if let Some(r) = wmcore::dock_rect_for_identity(&rects, &instance, &class) {
                return Some((r, key));
            }
        }
        None
    }

    /// Animation origin/target rect for a window: its Dock
    /// icon rect, or — no tile — a rect centred in the Dock
    /// bar. Never a screen corner, never the bare bottom edge.
    /// Returns (rect, class, source).
    fn dock_anim_rect(&self, win: Window) -> ((i32, i32, i32, i32), String, &'static str) {
        self.dock_anim_rect_edge(win, None)
    }

    fn dock_anim_rect_edge(&self, win: Window, edge_hint: Option<&str>) -> ((i32, i32, i32, i32), String, &'static str) {
        if let Some((r, class)) = self.dock_icon_rect(win) {
            return (r, class, "dock");
        }
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let m = &self.theme.metrics;
        // R11: fallback sits in the Dock bar on its configured
        // edge (dock.toml position), not always bottom-centre.
        let edge = match edge_hint {
            Some(e) => e.to_string(),
            None => markhor_core::read_toml_json(&markhor_core::config_file("dock.toml"))
                .get("position").and_then(|v| v.as_str()).unwrap_or("bottom").to_string(),
        };
        let r = wmcore::fallback_dock_rect_edge(
            &edge, sw as i32, sh as i32, m.dock_icon_size, m.dock_padding,
            m.dock_dot_row_height, m.dock_bottom_margin);
        let (instance, class) = markhor_x11::window_class(&self.conn, win);
        (r, if !class.is_empty() { class } else { instance }, "fallback")
    }

    fn set_minimised(&mut self, win: Window, on: bool) {
        let Some(c) = self.clients.get(&win).cloned() else { return };
        if c.minimised == on {
            return;
        }
        // Effect first: genie and scale have different §3.7
        // durations, and the instant path depends on it.
        // R102: dock.toml was read+parsed three times before
        // the first animation frame (effect x2, edge, plus
        // fallback) — file IO on the anim-start path. Read once.
        let dock_cfg = markhor_core::read_toml_json(&markhor_core::config_file("dock.toml"));
        let effect = dock_cfg.get("minimise_effect")
            .and_then(|v| v.as_str()).unwrap_or("scale").to_string();
        let edge = dock_cfg.get("position")
            .and_then(|v| v.as_str()).unwrap_or("bottom").to_string();
        let dur = self.anim_duration_ms(
            if on { "minimise" } else { "restore" }, effect == "genie");
        if dur == 0 {
            // Instant path: publish a 0 measured duration so proofs
            // can tell Reduce Motion / zero scale from an animation.
            markhor_x11::set_cardinal(&self.conn, self.root, self.atoms.markhor_last_anim_ms, &[0]);
            self.set_minimised_now(win, on);
            return;
        }
        if self.anim.is_some() {
            // One animation at a time; a second request applies now.
            self.set_minimised_now(win, on);
            return;
        }
        let tb = self.tb_for(&c);
        // Minimise effect (dock.toml, Settings → Desktop & Dock):
        // "scale" shrinks the frame toward a small rect at the Dock
        // (the default); "slide" keeps the window's x/width and
        // sinks it into the bottom edge.
        // Genie/scale/restore target the app's own Dock icon
        // RECT; slide keeps the window's x/width and sinks to
        // the icon's bottom. Unknown icon falls back to a
        // rect centred in the Dock bar (never a corner).
        let (icon, class, source) = self.dock_anim_rect_edge(win, Some(&edge));
        let dock_rect = if effect == "slide" {
            // R11: slide sinks toward the Dock's edge, not
            // always down: a left/right Dock gets a vertical
            // slit at the icon's x, top sinks up.
            match edge.as_str() {
                "left" => (icon.0, c.y - tb, 6u32, c.h + tb as u32),
                "right" => (icon.0 + icon.2 - 6, c.y - tb, 6u32, c.h + tb as u32),
                "top" => (c.x, icon.1, c.w, 6u32),
                _ => (c.x, icon.1 + icon.3 - 6, c.w, 6u32),
            }
        } else if effect == "genie" {
            // Pour into the icon: full icon width, squashed
            // to a slit at the icon's bottom edge.
            (icon.0, icon.1 + icon.3 - 6, icon.2.max(1) as u32, 6u32)
        } else {
            // Scale: shrink into the icon rect itself.
            (icon.0, icon.1, icon.2.max(1) as u32, icon.3.max(1) as u32)
        };
        println!(
            "GENIE_TARGET class={} x={} y={} source={}",
            class,
            dock_rect.0 + dock_rect.2 as i32 / 2,
            dock_rect.1 + dock_rect.3 as i32 / 2,
            source
        );
        markhor_core::log(
            "markhor-wm",
            &format!(
                "GENIE_TARGET class={} x={} y={} source={}",
                class,
                dock_rect.0 + dock_rect.2 as i32 / 2,
                dock_rect.1 + dock_rect.3 as i32 / 2,
                source
            ),
        );
        // v0.1.4 stage 2: Magic Lamp runs in the reduced
        // profile too — same frame count and geometry churn
        // as scale (only the easing differs); the frame cap
        // is the cost control.
        let genie = effect == "genie";
        let frame_rect = (c.x, c.y - tb, c.w, c.h + tb as u32);
        if on {
            self.anim = Some(Anim {
                win,
                from: frame_rect,
                to: dock_rect,
                start: std::time::Instant::now(),
                dur_ms: dur,
                minimise: true,
                genie, kind: "minimise", frames: 0, client: (c.w, c.h), snap: None,
            });
        } else {
            // Restore: apply the state change + map at full geometry
            // first (same flush cycle), then shrink to the Dock rect
            // and animate back out — no full-size flash is painted
            // because the paint block runs after this event.
            self.set_minimised_now(win, false);
            self.apply_frame_rect(&c, dock_rect, (c.w, c.h));
            self.anim = Some(Anim {
                win,
                from: dock_rect,
                to: frame_rect,
                start: std::time::Instant::now(),
                dur_ms: dur,
                minimise: false,
                genie, kind: "restore", frames: 0, client: (c.w, c.h), snap: None,
            });
        }
        // r300fix batch3: snapshot warp for the chosen
        // effect (preview == reality). Minimise captures
        // the live frame and caches it for restore;
        // restore replays the cache (geometry fallback
        // when there is none, e.g. after a WM restart).
        let effect_name: &'static str = match effect.as_str() {
            "slide" => "slide",
            "genie" => "genie",
            _ => "scale",
        };
        if on {
            let image = self.capture_frame_snapshot(&c);
            if let Some(img) = &image {
                self.anim_snaps.insert(win, img.clone());
            }
            self.start_snap_anim(effect_name, &edge, frame_rect, image);
        } else {
            let image = self.anim_snaps.get(&win).cloned();
            if image.is_some() {
                self.start_snap_anim(effect_name, &edge, frame_rect, image);
            }
        }
        if let Some(comp) = &mut self.comp {
            comp.dirty = true;
        }
        self.sync_grips(win);
        let _ = self.conn.flush();
    }

    /// Configure a client's frame + client window to an explicit
    /// frame rect (animation steps; layout() remains the authority
    /// for the stored geometry).
    fn apply_frame_rect(&self, c: &Client, r: (i32, i32, u32, u32), client: (u32, u32)) {
        let tb = self.tb_for(c);
        let _ = self.conn.configure_window(
            c.frame,
            &ConfigureWindowAux::new().x(r.0).y(r.1).width(r.2.max(1)).height(r.3.max(1)),
        );
        // Client held at the animation's frozen size (see
        // Anim::client); the frame clips it. Configure with
        // the same size is a no-op for the app — no reflow.
        // Centre-anchored (bottom for minimise) so a CSD
        // headerbar never stretches/pours from the top.
        let minimise = self.anim.as_ref()
            .map(|a| a.win == c.win && a.minimise).unwrap_or(false);
        let (ox, oy) = wmcore::anim_client_offset(
            (r.2, r.3), client, tb, minimise);
        let _ = self.conn.configure_window(
            c.win,
            &ConfigureWindowAux::new().x(ox).y(oy).width(client.0.max(1)).height(client.1.max(1)),
        );
        // Corners stay rounded for every step, maximised
        // target included (layout() squares it on settle).
        // CSD keeps the app's own silhouette.
        if !c.csd { self.shape_frame_rect(c.frame, r.2, r.3); }
    }

    /// Arm/extend the settle window for a window whose backing
    /// pixmap may still be finalising (map/configure/unmap/
    /// fresh frame). Region-scoped during motion; the full
    /// paint is debounced to settle expiry in
    /// paint_compositor (v0.0.151).
    fn arm_settle(&mut self, win: Option<Window>) {
        // Animation ticks note their own regions; settle
        // repaints on top were duplicate full-box paints.
        if self.anim.is_some() { return; }
        self.settle_until = Some(
            std::time::Instant::now()
                + std::time::Duration::from_millis(self.theme.metrics.compositor_settle_ms),
        );
        if let Some(w) = win {
            if !self.settle_windows.contains(&w) {
                self.settle_windows.push(w);
            }
        }
    }

    /// Compositor paint, paced + settle-aware (v0.0.151).
    /// Called after every event and on idle wakes so a paced
    /// (deferred) paint or a settle expiry never waits for
    /// unrelated input. Damage coalesces while pacing defers.
    fn paint_compositor(&mut self) {
        // r300fix2 (item 9, Mochi black shadow box): a
        // silhouette-shaped CSD client (desktop pet clipped to
        // its outline in a transparent canvas) must not cast
        // the rectangular frame shadow. The pet shapes itself
        // just after mapping, so recheck unknown CSD clients
        // on a 400 ms throttle; once shaped, always shaped
        // (pose changes keep the silhouette), and the set is
        // pruned to live clients so a reused window id cannot
        // inherit the exclusion. Runs BEFORE the dirty check:
        // a static pet produces no damage, so a dirty-gated
        // recheck never fired and the box stayed (proven in
        // the r300fix2 sweep). Attempts cap at 25 (~10 s) so
        // ordinary CSD windows are not queried forever.
        if self.shaped_checked_at
            .map(|t| t.elapsed() >= std::time::Duration::from_millis(400))
            .unwrap_or(true)
        {
            self.shaped_checked_at = Some(std::time::Instant::now());
            self.shaped_clients.retain(|w| self.clients.contains_key(w));
            self.shaped_attempts.retain(|w, _| self.clients.contains_key(w));
            let unknown: Vec<(Window, u32, u32)> = self.clients.values()
                .filter(|cl| cl.csd && !self.shaped_clients.contains(&cl.win)
                    && self.shaped_attempts.get(&cl.win).copied().unwrap_or(0) < 25)
                .map(|cl| (cl.win, cl.w, cl.h)).collect();
            for (win, w, h) in unknown {
                *self.shaped_attempts.entry(win).or_insert(0) += 1;
                let rects = x11rb::protocol::shape::get_rectangles(
                    &self.conn, win, x11rb::protocol::shape::SK::BOUNDING)
                    .ok().and_then(|c| c.reply().ok())
                    .map(|r| r.rectangles.iter()
                        .map(|r| (r.x as i32, r.y as i32,
                                  r.width as u32, r.height as u32))
                        .collect::<Vec<_>>())
                    .unwrap_or_default();
                if std::env::var("MARKHOR_WM_DEBUG").is_ok() {
                    let area: u64 = rects.iter().map(|r| r.2 as u64 * r.3 as u64).sum();
                    markhor_core::log("markhor-wm", &format!(
                        "SHAPE_CHECK win={:#x} rects={} area={} win_area={}",
                        win, rects.len(), area, w as u64 * h as u64));
                }
                if wmcore::silhouette_shape(&rects, w, h) {
                    markhor_core::log("markhor-wm", &format!(
                        "SHAPED_CLIENT win={:#x} silhouette - no rect shadow", win));
                    self.shaped_clients.insert(win);
                    if let Some(c) = &mut self.comp { c.request_full(); }
                }
            }
        }
        // Settle: region repaints while open, one full paint
        // on expiry (motion stopped for the whole window).
        if let Some(until) = self.settle_until {
            if std::time::Instant::now() < until {
                let wins = self.settle_windows.clone();
                if let Some(c) = &mut self.comp {
                    for w in wins {
                        c.note_window(w);
                    }
                    c.dirty = true;
                }
            } else {
                self.settle_until = None;
                self.settle_windows.clear();
                if let Some(c) = &mut self.comp {
                    c.request_full();
                }
            }
        }
        let dirty = self.comp.as_ref().map(|c| c.dirty).unwrap_or(false);
        if !dirty {
            return;
        }
        // Pace to the frame-interval token: full profile
        // frame_fps (60 default), reduced keeps
        // remote_frame_fps. The first paint is immediate.
        let interval = self.frame_interval();
        if let Some(last) = self.last_comp_paint {
            if last.elapsed() < std::time::Duration::from_millis(interval) {
                return; // coalesce; idle wake paints when due
            }
        }
        self.paint_count += 1;
        let paint_sync = self.paint_count % 8 == 0;
        let fresh: Vec<Window> = match &mut self.comp {
            Some(c) if c.dirty => {
                // Window drop shadows (v0.0.9): every framed,
                // non-maximised window casts the token shadow.
                // Shadows drop during motion on a measured-slow
                // machine (they return on the settled paint);
                // an animating window keeps its rounded mask
                // even when its TARGET is maximised — excluding
                // it by flag made the whole maximise square-
                // cornered comp-on.
                let motion = self.anim.is_some() || self.switch_anim.is_some()
                    || !matches!(self.drag, Drag::None);
                let anim_win = self.anim.as_ref().map(|a| a.win);
                c.shadow_for = if motion && !self.governor.shadows_during_motion() {
                    Default::default()
                } else {
                    // The MOVING window never casts one: its size
                    // changes every step, so the shadow cache
                    // missed every step and re-blurred a
                    // window-sized silhouette per frame — the
                    // single biggest animation cost measured.
                    // It returns on the settled paint.
                    self.clients.values()
                        .filter(|cl| !cl.maximised && !cl.fullscreen && anim_win != Some(cl.win)
                            && !self.shaped_clients.contains(&cl.win))
                        .map(|cl| cl.frame).collect()
                };
                c.shadow_radius = self.theme.metrics.shadow_radius;
                c.shadow_alpha = self.theme.metrics.shadow_alpha;
                c.shadow_offset_y = self.theme.metrics.shadow_offset_y;
                c.shadow_corner = self.theme.metrics.window_radius;
                // Item L: rounded-corner masks for framed windows
                // (maximised/fullscreen stay square, like macOS).
                c.corner_radius = self.theme.metrics.window_radius.round() as i32;
                // Silhouette clients keep their own shape mask
                // (comp.rs) — a rounded-rect mask would win
                // over it and re-square the pet's outline.
                c.round_full = self
                    .clients
                    .values()
                    .filter(|cl| ((!cl.maximised && !cl.fullscreen) || anim_win == Some(cl.win))
                        && !self.shaped_clients.contains(&cl.win))
                    .map(|cl| cl.frame)
                    .collect();
                c.round_bottom = self
                    .clients
                    .values()
                    .filter(|cl| ((!cl.maximised && !cl.fullscreen) || anim_win == Some(cl.win))
                        && !self.shaped_clients.contains(&cl.win))
                    .map(|cl| cl.win)
                    .collect();
                let (sw2, sh2) = markhor_x11::screen_size(&self.conn, self.screen);
                let px = markhor_theme::Colors::pixel_of(&self.theme.theme.colors.background);
                let t0 = std::time::Instant::now();
                let (fresh, area) = c.paint(&self.conn, self.root, sw2, sh2, px);
                // Server-side XRender is async; a flush does not
                // wait for it. The round-trip below is what makes
                // the measurement honest (and paces us to the
                // server instead of queueing frames it is still
                // drawing — input lag on a slow guest).
                // Sync round-trip every 8th paint only
                // (2026-12-30): per-paint sync serialised
                // the WM behind software XRender and was a
                // direct cause of 2-3 frame animations; the
                // governor EMA stays honest from the sampled
                // paints, frames queue at most 8 deep.
                if paint_sync {
                    let _ = self.conn.get_input_focus().ok().and_then(|c| c.reply().ok());
                }
                let paint_ms = t0.elapsed().as_secs_f64() * 1000.0;
                if area > 10_000 { self.governor.note_paint(paint_ms); }
                if area > 0 {
                    markhor_x11::set_cardinal(&self.conn, self.root, self.atoms.markhor_last_paint_area, &[area.min(u32::MAX as u64) as u32]);
                }
                fresh
            }
            _ => Vec::new(),
        };
        self.last_comp_paint = Some(std::time::Instant::now());
        // Frames whose backing pixmap was named for the first
        // time in that paint get their decorations redrawn
        // (see comp::paint).
        if !fresh.is_empty() {
            let mut redrawn: Vec<Window> = Vec::new();
            for w in &fresh {
                if let Some(&client) = self.frame_of.get(w) {
                    self.draw_frame_forced(client);
                    redrawn.push(*w);
                }
            }
            // Arm the settle window ONLY when a frame was
            // redrawn (client windows re-name on every damage
            // paint; arming there would settle after every
            // keystroke). Map/Configure/Unmap arm their own.
            if !redrawn.is_empty() && self.settle_until.is_none() {
                for w in redrawn {
                    self.arm_settle(Some(w));
                }
            }
            if let Some(c) = &mut self.comp {
                if self.settle_until.is_some() {
                    c.dirty = true;
                }
            }
        }
        let _ = self.conn.flush();
    }

    /// Advance the running animation (called every loop iteration).
    /// v0.1.4 stage 2: start a window geometry animation
    /// (open/maximise/fullscreen) when motion is on and no
    /// other window animation runs. Returns false = caller
    /// applies final geometry instantly. The bounding shape
    /// follows every step (2026-12-19 — clearing it for the
    /// run was the black square corners in every animation);
    /// layout() on the settled frame reapplies grips/titlebar.
    fn start_geometry_anim(&mut self, win: Window, from: (i32, i32, u32, u32),
                           kind: &'static str) -> bool {
        let dur = wmcore::spec_motion_ms(kind, false,
            self.theme.metrics.motion_ms_perf(MotionKind::Window, self.reduced()),
            240).0;
        if dur == 0 || self.anim.is_some() || self.switch_anim.is_some() {
            return false;
        }
        let Some(c) = self.clients.get(&win).cloned() else { return false };
        let tb = self.tb_for(&c);
        let to = (c.x, c.y - tb, c.w, c.h + tb as u32);
        if from == to { return false; }
        // Frozen client: the larger end, clipped by the frame.
        let client = (from.2.max(to.2),
            from.3.saturating_sub(tb as u32).max(to.3.saturating_sub(tb as u32)).max(1));
        self.apply_frame_rect(&c, from, client);
        self.anim = Some(Anim { win, from, to,
            start: std::time::Instant::now(), dur_ms: dur,
            minimise: false, genie: false, kind, frames: 0, client, snap: None });
        self.last_anim_tick = std::time::Instant::now()
            - std::time::Duration::from_millis(1000);
        if let Some(comp) = &mut self.comp { comp.dirty = true; }
        let _ = self.conn.flush();
        true
    }

    fn tick_switch(&mut self) {
        let interval = self.frame_interval();
        let Some(a) = &mut self.switch_anim else { return };
        if a.frames > 0 && self.last_anim_tick.elapsed()
            < std::time::Duration::from_millis(interval) { return; }
        self.last_anim_tick = std::time::Instant::now();
        a.frames += 1;
        let t = (a.start.elapsed().as_millis() as f64 / a.dur_ms.max(1) as f64).min(1.0);
        let e = markhor_theme::ease_in_out(t);
        let (dir, dist) = (a.dir as f64, a.dist);
        let incoming = a.incoming.clone();
        let outgoing = a.outgoing.clone();
        for (_, frame, x) in &incoming {
            let _ = self.conn.configure_window(*frame, &ConfigureWindowAux::new()
                .x(x + (dir * dist * (1.0 - e)).round() as i32));
        }
        for (_, frame, x) in &outgoing {
            let _ = self.conn.configure_window(*frame, &ConfigureWindowAux::new()
                .x(x - (dir * dist * e).round() as i32));
        }
        if let Some(comp) = &mut self.comp { comp.request_full(); comp.dirty = true; }
        if t >= 1.0 {
            let a = self.switch_anim.take().unwrap();
            println!("WM_ANIM kind=workspace frames={} dur_ms={} measured_ms={}",
                a.frames, a.dur_ms, a.start.elapsed().as_millis());
            for (w, frame, _) in &a.outgoing {
                self.ignore_unmap.insert(*w);
                let _ = self.conn.unmap_window(*frame);
            }
            for (w, _, _) in &a.incoming { self.layout(*w); }
            self.sync_all_grips();
        }
        let _ = self.conn.flush();
    }

    fn tick_wp_fade(&mut self) {
        let Some((e, old)) = self.wp_fade.clone() else { return };
        if !e.due(self.frame_interval()) { return; }
        e.note_frame();
        if let (Some(pix), Some(new)) = (self.wallpaper_pixmap, self.wallpaper_surface.clone()) {
            let (sw, sh) = self.wallpaper_size;
            let mut mix = markhor_render::new_surface(sw as i32, sh as i32);
            if let Ok(ctx) = cairo::Context::new(&mix) {
                let _ = ctx.set_source_surface(&old, 0.0, 0.0);
                let _ = ctx.paint();
                let _ = ctx.set_source_surface(&new, 0.0, 0.0);
                let _ = ctx.paint_with_alpha(e.progress());
            }
            markhor_render::present(&self.conn, pix, &mut mix, 0, 0);
            if let Some(c) = &mut self.comp { c.note_background_content_changed(); c.dirty = true; }
        }
        if !e.active() { self.wp_fade = None; }
        let _ = self.conn.flush();
    }

    /// Capture a frame's pixels for the snapshot warp.
    fn capture_frame_snapshot(&self, c: &Client) -> Option<cairo::ImageSurface> {
        let fh = c.h + self.tb_for(c) as u32;
        let mut t = markhor_render::capture_window(&self.conn, c.frame, c.w, fh)?;
        if !c.csd {
            // Depth-24 client in a 32-bit frame: alpha 0.
            if let Ok(mut d) = t.data() {
                for px in d.chunks_exact_mut(4) { px[3] = 255; }
            }
            t.mark_dirty();
        }
        Some(t)
    }

    /// Attach a snapshot warp to the running animation:
    /// create the override overlay, unmap the real frame,
    /// paint the first frame. Returns false (geometry
    /// fallback) when no snapshot is available.
    fn start_snap_anim(&mut self, effect: &'static str, edge: &str,
                       full: (i32, i32, u32, u32),
                       image: Option<cairo::ImageSurface>) -> bool {
        let Some(image) = image else { return false };
        let Some(a) = &self.anim else { return false };
        let win = a.win;
        let Some(c) = self.clients.get(&win).cloned() else { return false };
        let overlay = match markhor_x11::create_argb_window(
            &self.conn, self.screen, self.root,
            full.0 as i16, full.1 as i16,
            full.2.min(8192) as u16, full.3.min(8192) as u16,
            self.visual, self.colormap, EventMask::EXPOSURE, true,
        ) {
            Ok(w) => w,
            Err(_) => return false,
        };
        markhor_x11::set_str_property(&self.conn, overlay,
            AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(),
            "markhor-anim-snapshot");
        if let Some(a) = &mut self.anim {
            a.snap = Some(SnapAnim {
                overlay, image, effect,
                edge: edge.to_string(), full,
            });
        }
        self.ignore_unmap.insert(win);
        let _ = self.conn.unmap_window(c.frame);
        let _ = self.conn.map_window(overlay);
        // Above the Dock so the warp pours over it, like
        // macOS; shell restacks on settle via layout().
        let _ = self.conn.configure_window(overlay,
            &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
        self.paint_snap_anim(0.0);
        println!("WM_ANIM_SNAP kind={} effect={}",
            self.anim.as_ref().map(|a| a.kind).unwrap_or(""), effect);
        true
    }

    /// Paint the snapshot warp at progress t (0..1 in the
    /// animation's own direction).
    fn paint_snap_anim(&mut self, t: f64) {
        let Some(a) = &self.anim else { return };
        let Some(snap) = &a.snap else { return };
        let (from, to, minimise, kind) = (a.from, a.to, a.minimise, a.kind);
        let ease = wmcore::spec_motion_ms(kind, snap.effect == "genie", 1, 1).1;
        let p = wmcore::ease(ease, t.clamp(0.0, 1.0));
        // Destination geometry, exactly the preview math.
        let strips: Vec<wmcore::GenieStrip> = match snap.effect {
            "genie" => {
                let q = if minimise { p } else { 1.0 - p };
                wmcore::genie_strips(snap.full, if minimise { to } else { from }, q, 28)
            }
            "slide" => {
                let r = if minimise {
                    wmcore::slide_rect(snap.full, to, p, &snap.edge)
                } else {
                    wmcore::slide_rect(snap.full, from, 1.0 - p, &snap.edge)
                };
                vec![wmcore::GenieStrip {
                    src_y0: 0.0, src_y1: 1.0,
                    dst: (r.0 as f64, r.1 as f64, r.2 as f64, r.3 as f64),
                }]
            }
            _ => {
                let r = wmcore::anim_rect_eased(from, to, t, false, ease);
                vec![wmcore::GenieStrip {
                    src_y0: 0.0, src_y1: 1.0,
                    dst: (r.0 as f64, r.1 as f64, r.2 as f64, r.3 as f64),
                }]
            }
        };
        // Clip slide to the screen/Dock edge: the overlay
        // bbox is the strip union intersected with screen.
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let mut x0 = f64::MAX; let mut y0 = f64::MAX;
        let mut x1 = f64::MIN; let mut y1 = f64::MIN;
        for st in &strips {
            x0 = x0.min(st.dst.0); y0 = y0.min(st.dst.1);
            x1 = x1.max(st.dst.0 + st.dst.2);
            y1 = y1.max(st.dst.1 + st.dst.3);
        }
        let bx = x0.floor().max(0.0) as i32;
        let by = y0.floor().max(0.0) as i32;
        let bw = (x1.ceil() as i32 - bx).min(sw as i32 - bx).max(1);
        let bh = (y1.ceil() as i32 - by).min(sh as i32 - by).max(1);
        let overlay = snap.overlay;
        let _ = self.conn.configure_window(overlay,
            &ConfigureWindowAux::new().x(bx).y(by)
                .width(bw as u32).height(bh as u32));
        let mut surf = markhor_render::new_surface(bw, bh);
        {
            let ctx = cairo::Context::new(&surf).unwrap();
            let img = &snap.image;
            let (iw, ih) = (img.width() as f64, img.height() as f64);
            // Fade into the icon at the very end (and out
            // of it on restore), macOS-style.
            // Comp-off there is no blending: alpha would
            // render grey/black, so no fade and the
            // overlay is shaped to the warp silhouette.
            let comp_on = self.comp.is_some();
            let fade = if !comp_on {
                1.0
            } else if minimise || kind == "close" {
                1.0 - ((p - 0.82) / 0.18).clamp(0.0, 1.0) * 0.45
            } else {
                0.55 + (p / 0.18).clamp(0.0, 1.0) * 0.45
            };
            let radius = self.theme.metrics.window_radius;
            for st in &strips {
                let (dx, dy, dw, dh) = (st.dst.0 - bx as f64, st.dst.1 - by as f64,
                                        st.dst.2, st.dst.3);
                if dw < 0.5 || dh < 0.25 { continue; }
                ctx.save().unwrap();
                // Rounded corners follow the warp: clip each
                // strip to the rounded rect of the whole
                // destination (single-strip effects) — genie
                // strips clip to their own rect, the funnel
                // silhouette carries the shape.
                if strips.len() == 1 {
                    let r = radius.min(dw / 2.0).min(dh / 2.0);
                    markhor_render::rounded_rect(&ctx, dx, dy, dw, dh, r);
                    ctx.clip();
                } else {
                    ctx.rectangle(dx, dy, dw, dh + 0.6);
                    ctx.clip();
                }
                ctx.translate(dx, dy);
                ctx.scale(dw / iw, dh / (ih * (st.src_y1 - st.src_y0).max(0.001)));
                ctx.translate(0.0, -st.src_y0 * ih);
                let pat = cairo::SurfacePattern::create(img);
                pat.set_filter(cairo::Filter::Bilinear);
                let _ = ctx.set_source(&pat);
                let _ = ctx.paint_with_alpha(fade);
                ctx.restore().unwrap();
            }
        }
        if self.comp.is_none() {
            let rects: Vec<(i32, i32, i32, i32)> = strips.iter().map(|st| {
                ((st.dst.0 - bx as f64).floor() as i32,
                 (st.dst.1 - by as f64).floor() as i32,
                 st.dst.2.ceil() as i32,
                 (st.dst.3 + 1.0).ceil() as i32)
            }).collect();
            markhor_render::shape_window_rects(&self.conn, overlay, &rects);
        }
        markhor_render::present(&self.conn, overlay, &mut surf, 0, 0);
        if let Some(comp) = &mut self.comp {
            comp.note_rect(bx, by, bw, bh);
            comp.dirty = true;
        }
        let _ = self.conn.flush();
    }

    /// Destroy the snapshot overlay (settle / cancel).
    fn finish_snap_anim(&mut self) {
        if let Some(a) = &mut self.anim {
            if let Some(snap) = a.snap.take() {
                let _ = self.conn.destroy_window(snap.overlay);
            }
        }
    }

    fn tick_anim(&mut self) {
        // Close refused (save prompt) or hung (no pong):
        // restore geometry at 700 ms; a ping-advertising
        // client that never ponged gets the Force Quit
        // dialog at the threshold (round-4 — before this a
        // hung app's close button silently did nothing,
        // forever). A ponged client is alive: restore and
        // stand down, its save prompt owns the refusal.
        if let Some(pc) = self.pending_close {
            let win = pc.win;
            if !self.clients.contains_key(&win) {
                self.pending_close = None;
                self.close_refused.remove(&win);
                if self.force_quit_dialog.as_ref().map(|d| d.1) == Some(win) {
                    self.close_force_quit_dialog();
                }
            } else {
                let elapsed_ms = pc.at.elapsed().as_millis() as u64;
                if !pc.restored && elapsed_ms > 700
                    && self.anim.as_ref().map(|a| a.win) != Some(win)
                {
                    if let Some(p) = &mut self.pending_close {
                        p.restored = true;
                    }
                    self.close_refused.insert(win, std::time::Instant::now());
                    println!("CLOSE_REFUSED win={:#x} geometry restored pong={}", win, pc.pong);
                    self.layout(win);
                }
                let threshold_ms: u64 = std::env::var("MARKHOR_WM_HUNG_MS")
                    .ok().and_then(|v| v.parse().ok()).unwrap_or(5_000);
                if wmcore::hung_dialog_due(elapsed_ms, pc.ping, pc.pong, threshold_ms) {
                    self.pending_close = None;
                    println!("HUNG_CLIENT win={:#x} no pong in {}ms", win, elapsed_ms);
                    self.open_force_quit_dialog(win);
                } else if pc.pong && pc.restored {
                    self.pending_close = None;
                } else if !pc.ping && pc.restored
                    && elapsed_ms > 20_000
                {
                    // No-ping client: nothing more to learn;
                    // the second-attempt path stays armed via
                    // close_refused's own 20 s window.
                    self.pending_close = None;
                }
            }
        }
        // v0.1.4 stage 2: Mission Deck entrance ticks here,
        // every loop pass. It used to sit after event handling,
        // and the idle path (no event -> sleep -> continue)
        // never reached it: the entrance only advanced when
        // unrelated X events arrived.
        if self.mc.as_ref().map(|s| s.entrance.active()).unwrap_or(false)
            && self.theme.metrics.animations_on()
            && self.last_mc_draw.elapsed()
                >= std::time::Duration::from_millis(
                    self.frame_interval())
        {
            self.last_mc_draw = std::time::Instant::now();
            self.draw_mission_control();
        }
        self.tick_switch();
        self.tick_wp_fade();
        if self.anim.is_none() {
            return;
        }
        // v0.0.28 frame pacing: cap animation frames at the
        // profile rate (30 fps reduced) instead of every 8 ms
        // loop pass (~125 fps of full-window geometry churn).
        let interval = self.frame_interval();
        if self.last_anim_tick.elapsed() < std::time::Duration::from_millis(interval) {
            return;
        }
        self.last_anim_tick = std::time::Instant::now();
        if let Some(a) = &mut self.anim { a.frames += 1; }
        let Some(a) = &self.anim else { return };
        let (win, minimise) = (a.win, a.minimise);
        let elapsed = a.start.elapsed().as_millis() as u64;
        let t = if a.dur_ms == 0 {
            1.0
        } else {
            (elapsed as f64 / a.dur_ms as f64).min(1.0)
        };
        // §3.7 easing per kind: maximise/full-screen/minimise
        // ease-in-out (true frame interpolation), open/restore
        // ease-out from the Dock icon. Whole pixels, exact
        // endpoints — wmcore::anim_rect_eased.
        let ease = wmcore::spec_motion_ms(a.kind, a.genie, 1, 1).1;
        let rect = wmcore::anim_rect_eased(a.from, a.to, t, a.genie, ease);
        let client = self.anim.as_ref().map(|a| a.client).unwrap_or((rect.2, rect.3));
        if self.anim.as_ref().map(|a| a.snap.is_some()).unwrap_or(false) {
            self.paint_snap_anim(t);
        } else if let Some(c) = self.clients.get(&win).cloned() {
            self.apply_frame_rect(&c, rect, client);
            // Titlebar re-raster+present EVERY tick was a
            // large share of the 2-3-frames-per-animation
            // budget on weak boxes (2026-12-30 measured).
            // The frame bg pixel carries the strip between
            // redraws; draw at the midpoint and on settle
            // (layout) — traffic lights appear as the
            // window reaches readable size.
            let frames = self.anim.as_ref().map(|a| a.frames).unwrap_or(0);
            if rect.3 > self.tb_for(&c) as u32 + 8
                && (t >= 1.0 || (t >= 0.5 && frames % 3 == 0)) {
                self.frame_draw_size = Some((win, rect.2, rect.3));
                self.draw_frame_forced(win);
                self.frame_draw_size = None;
            }
        }
        if let Some(comp) = &mut self.comp {
            // 2026-12-19: REGION paint, not full-screen. The
            // old full repaint per tick (wallpaper SRC + every
            // shadow + every window, software XRender) is what
            // a 2-core guest cannot do at any frame rate. The
            // vacated-area logic in comp::paint already repaints
            // the shadow-grown OLD box of anything that moved or
            // resized since the last paint (the genie ghost that
            // motivated full paints predates it); noting the new
            // shadow-grown rect covers the rest.
            comp.note_rect(rect.0, rect.1, rect.2 as i32, rect.3 as i32);
            comp.dirty = true;
        }
        if t >= 1.0 {
            // Snapshot overlay down before the real frame
            // returns (same flush: no gap, no double).
            let had_snap = self.anim.as_ref()
                .map(|a| a.snap.is_some()).unwrap_or(false);
            if had_snap {
                self.finish_snap_anim();
                if !minimise {
                    if let Some(c) = self.clients.get(&win).cloned() {
                        if c.desktop == self.current_desktop {
                            let _ = self.conn.map_window(c.frame);
                            let _ = self.conn.map_window(c.win);
                        }
                    }
                }
            }
            let done = self.anim.take();
            if let Some(a) = &done {
                println!("WM_ANIM kind={} frames={} dur_ms={} measured_ms={} paint_ema_ms={:.1}",
                    a.kind, a.frames, a.dur_ms, a.start.elapsed().as_millis(), self.governor.paint_ema_ms);
            }
            let kind = done.as_ref().map(|a| a.kind).unwrap_or("");
            let measured = done.map(|a| a.start.elapsed().as_millis() as u32).unwrap_or(0);
            markhor_x11::set_cardinal(&self.conn, self.root, self.atoms.markhor_last_anim_ms, &[measured]);
            if minimise {
                self.set_minimised_now(win, true);
            } else if kind == "close" {
                self.close_client_now(win);
            } else {
                self.layout(win); // snap to the exact stored geometry
            }
        }
        let _ = self.conn.flush();
    }

    fn set_minimised_now(&mut self, win: Window, on: bool) {
        let Some(mut c) = self.clients.get(&win).cloned() else { return };
        if c.minimised == on {
            return;
        }
        c.minimised = on;
        if on && self.traffic_hover == Some(win) {
            self.traffic_hover = None;
        }
        self.ignore_unmap.insert(win);
        if on {
            let _ = self.conn.unmap_window(c.frame);
        } else if c.desktop == self.current_desktop {
            let _ = self.conn.map_window(c.frame);
            let _ = self.conn.map_window(c.win);
        }
        // R11: restoring a window that lives on another Place
        // (Stage/show-desktop set, Dock) changes its state
        // only — mapping it here showed it on the wrong Place.
        // switch_desktop maps it on arrival; focus() switches
        // first, so the normal restore path is unaffected.
        self.set_wm_state(&c);
        self.clients.insert(win, c);
        if on && self.active == Some(win) {
            // R11: the old fallback had no Place check and set
            // input focus directly — minimising the active
            // window could focus an unmapped window on another
            // Place (keys nowhere, stale active/frame paint).
            // focus_fallback is Place-scoped and publishes.
            self.active = None;
            self.focus_fallback("active-minimised");
        }
        self.publish_clients();
        self.sync_grips(win);
        let _ = self.conn.flush();
    }

    fn close_client(&mut self, win: Window) {
        // r100fix1: an indicator window's close hides it
        // back to the tray — these apps ignore WM_DELETE
        // (owner: "can't close, only minimise"), and killing
        // the daemon from a window button would be wrong.
        if self.clients.get(&win).map(|c| c.indicator).unwrap_or(false) {
            println!("INDICATOR_WINDOW_CLOSE_HIDES win={:#x}", win);
            self.set_minimised(win, true);
            return;
        }
        // Close animation (2026-12-30 owner (2)): shrink
        // toward the window centre, THEN WM_DELETE. If the
        // app refuses (save prompt) pending_close restores
        // the geometry. Instant when motion is off, another
        // animation runs, or the window is tiny/background.
        let animate = self.clients.get(&win).map(|c| {
            !c.background && !c.minimised && c.w >= 200 && c.h >= 140
        }).unwrap_or(false);
        if animate && self.anim.is_none() && self.switch_anim.is_none()
            && self.theme.metrics.animations_on()
            && self.theme.metrics.effective_intensity() > 0.001
        {
            if let Some(c) = self.clients.get(&win).cloned() {
                let tb = self.tb_for(&c);
                let from = (c.x, c.y - tb, c.w, c.h + tb as u32);
                let to = wmcore::close_target_rect(from);
                if self.start_geometry_anim(win, from, "close") {
                    // start_geometry_anim targets stored geo;
                    // retarget to the shrink rect.
                    if let Some(a) = &mut self.anim {
                        a.to = to;
                    }
                    // Snapshot shrink: content scales toward
                    // the centre instead of cropping.
                    let image = self.capture_frame_snapshot(&c);
                    self.start_snap_anim("scale", "bottom", from, image);
                    return; // tick_anim sends the delete
                }
            }
        }
        self.close_client_now(win);
    }

    fn close_client_now(&mut self, win: Window) {
        // Prefer WM_DELETE_WINDOW; fall back to killing the client.
        let protocols = markhor_x11::get_cardinals(&self.conn, win, self.atoms.wm_protocols);
        let ping = protocols.contains(&self.atoms.net_wm_ping);
        self.pending_close = Some(PendingClose {
            win, at: std::time::Instant::now(),
            ping, pong: false, restored: false,
        });
        if protocols.contains(&self.atoms.wm_delete_window) {
            // Round-4 hung detection: ping BEFORE the delete
            // (Xvfb proof: delete-first meant a clean-exit
            // app died before ever seeing the ping, and an
            // app that hangs in teardown/save-prompt after
            // the delete would never pong either). A live
            // app pongs, then handles the delete; no pong
            // within the threshold = not responding ->
            // Force Quit dialog (tick_anim).
            if ping {
                let ev = ClientMessageEvent::new(
                    32,
                    win,
                    self.atoms.wm_protocols,
                    [self.atoms.net_wm_ping, 0, win, 0, 0],
                );
                let _ = self.conn.send_event(false, win, EventMask::NO_EVENT, ev);
            }
            let ev = ClientMessageEvent::new(
                32,
                win,
                self.atoms.wm_protocols,
                [self.atoms.wm_delete_window, 0, 0, 0, 0],
            );
            let _ = self.conn.send_event(false, win, EventMask::NO_EVENT, ev);
        } else {
            let _ = self.conn.kill_client(win);
        }
        let _ = self.conn.flush();
        // Second close attempt shortly after a refused one:
        // the user is telling us the window will not go.
        // Offer Force Quit now (explicit click still
        // required to kill) — this is also the only path
        // for clients without _NET_WM_PING.
        let since = self.close_refused.get(&win)
            .map(|t| t.elapsed().as_millis() as u64);
        if wmcore::close_refused_recently(since)
            && self.clients.contains_key(&win)
        {
            println!("CLOSE_SECOND_ATTEMPT win={:#x} offering force quit", win);
            self.open_force_quit_dialog(win);
        }
    }

    fn client_display_name(&self, win: Window) -> String {
        match self.clients.get(&win) {
            Some(c) if !c.title.trim().is_empty() => {
                c.title.trim().chars().take(42).collect()
            }
            Some(c) if !c.class.is_empty() => c.class.clone(),
            Some(c) if !c.instance.is_empty() => c.instance.clone(),
            _ => "This app".into(),
        }
    }

    /// "X is not responding — Wait / Force Quit" (round-4).
    /// Same card pattern as the logout confirm. Force Quit
    /// is XKillClient: the hung app's X connection is cut,
    /// which is the standard WM remedy (GNOME/Metacity).
    fn open_force_quit_dialog(&mut self, target: Window) {
        if self.force_quit_dialog.is_some()
            || !self.clients.contains_key(&target)
        {
            return;
        }
        let mon = markhor_x11::primary_monitor(&self.conn, self.screen);
        let (x, y, w, h) = markhor_x11::centered_rect(mon, 440, 190);
        let Ok(win) = markhor_x11::create_window(&self.conn, self.root,
            x as i16, y as i16, w as u16, h as u16,
            EventMask::BUTTON_PRESS | EventMask::KEY_PRESS | EventMask::EXPOSURE, true) else { return };
        markhor_x11::set_str_property(&self.conn, win, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), "markhor-force-quit");
        let _ = self.conn.map_window(win);
        let name = self.client_display_name(target);
        self.force_quit_dialog = Some((win, target, name));
        self.draw_force_quit_dialog();
        let _ = self.conn.set_input_focus(InputFocus::PARENT, win, Time::CURRENT_TIME);
        println!("FORCE_QUIT_DIALOG_SHOWN target={:#x}", target);
        let _ = self.conn.flush();
    }

    fn draw_force_quit_dialog(&mut self) {
        let Some((win, _, name)) = self.force_quit_dialog.clone() else { return };
        let m = self.theme.metrics.clone(); let t = self.theme.theme.clone();
        let mut surf = markhor_render::new_surface(440, 190);
        {
            let ctx = cairo::Context::new(&surf).unwrap();
            markhor_render::rounded_rect(&ctx, 0.0, 0.0, 440.0, 190.0, m.card_radius);
            ctx.clip();
            markhor_render::set(&ctx, t.colors.c(&t.colors.surface).with_alpha(1.0)); let _ = ctx.paint();
            markhor_render::stroke_rounded(&ctx, 0.0, 0.0, 440.0, 190.0, m.card_radius, t.colors.c(&t.colors.border), 1.0);
            markhor_render::draw_text_box(&ctx, 24.0, 24.0, 392.0, &m.font_family, m.font_size + 3.0,
                markhor_render::Weight::Semibold, t.colors.c(&t.colors.text),
                &format!("\u{201c}{}\u{201d} is not responding", name), true);
            // Two explicit lines: draw_text_box is single-line
            // with ellipsis (Xvfb proof truncated the body).
            markhor_render::draw_text_box(&ctx, 24.0, 62.0, 392.0, &m.font_family, m.font_size,
                markhor_render::Weight::Normal, t.colors.c(&t.colors.text),
                "It did not answer the close request.", true);
            markhor_render::draw_text_box(&ctx, 24.0, 84.0, 392.0, &m.font_family, m.font_size,
                markhor_render::Weight::Normal, t.colors.c(&t.colors.text),
                "Force Quit closes it now; unsaved work may be lost.", true);
            let (accent_fill, accent_ink) = t.colors.accent_pair();
            for (x, label, accent) in [(84.0, "Wait", false), (236.0, "Force Quit", true)] {
                let bg = if accent { accent_fill } else { t.colors.c(&t.colors.surface) };
                markhor_render::fill_rounded(&ctx, x, 132.0, 120.0, 36.0, 9.0, bg);
                markhor_render::stroke_rounded(&ctx, x + 0.5, 132.5, 119.0, 35.0, 9.0, t.colors.c(&t.colors.border), 1.0);
                let fg = if accent { accent_ink } else { t.colors.c(&t.colors.text) };
                markhor_render::draw_text_box_vcenter(&ctx, x, 132.0, 120.0, 36.0, &m.font_family,
                    m.font_size, markhor_render::Weight::Semibold, fg, label, true);
            }
        }
        markhor_render::shape_window_rounded(&self.conn, win, 0, 0, 440, 190, m.card_radius);
        markhor_render::present(&self.conn, win, &mut surf, 0, 0);
        let _ = self.conn.flush();
    }

    fn close_force_quit_dialog(&mut self) {
        if let Some((w, _, _)) = self.force_quit_dialog.take() {
            let _ = self.conn.destroy_window(w);
            self.focus_fallback("force-quit-dialog-closed");
        }
    }

    fn zone_at(&self, c: &Client, fx: i32, fy: i32) -> Zone {
        let tb = self.tb_for(c);
        let border = self.theme.metrics.resize_border.max(1);
        let corner = self.theme.metrics.resize_corner.max(1);
        let fw = c.w as i32;
        let fh = c.h as i32 + tb;
        if fy < tb {
            // The top few pixels are the north resize edge (with the
            // corners taking priority); the rest of the strip is the
            // draggable titlebar.
            if fy <= 3 {
                if fx < corner {
                    return Zone::NW;
                }
                if fx > fw - corner {
                    return Zone::NE;
                }
                return Zone::N;
            }
            if fx < corner && fy < corner {
                return Zone::NW;
            }
            if fx > fw - corner && fy < corner {
                return Zone::NE;
            }
            return Zone::Titlebar;
        }
        let west = fx <= border;
        let east = fx >= fw - border;
        let south = fy >= fh - border;
        match (west, east, south) {
            (true, _, true) => Zone::SW,
            (_, true, true) => Zone::SE,
            (true, _, _) => Zone::W,
            (_, true, _) => Zone::E,
            (_, _, true) => Zone::S,
            _ => Zone::Client,
        }
    }

    /// Resize zone for a press/motion INSIDE the client window.  The
    /// frame is exactly client-sized (plus the titlebar strip), so
    /// the E/S/W edges and the bottom corners are covered by the
    /// client itself: a press there arrives as a client event, and
    /// without this mapping edge resize would be focus-only (found
    /// by scripts/drag-proof.sh — no earlier proof ever dragged a
    /// real edge).  The north edge lives on the frame's titlebar
    /// strip (see zone_at).
    fn client_zone(&self, c: &Client, ex: i32, ey: i32) -> Zone {
        let border = self.theme.metrics.resize_border.max(1);
        let west = ex <= border;
        let east = ex >= c.w as i32 - border;
        let south = ey >= c.h as i32 - border;
        // CSD has no WM titlebar strip to own the north
        // edge, so the client's top border is it. Apps
        // that ask via _NET_WM_MOVERESIZE get the same drag.
        if c.csd && ey <= border {
            return match (west, east) {
                (true, _) => Zone::NW,
                (_, true) => Zone::NE,
                _ => Zone::N,
            };
        }
        match (west, east, south) {
            (true, _, true) => Zone::SW,
            (_, true, true) => Zone::SE,
            (true, _, _) => Zone::W,
            (_, true, _) => Zone::E,
            (_, _, true) => Zone::S,
            _ => Zone::Client,
        }
    }

    fn zone_cursor(&self, zone: Zone) -> &'static str {
        match zone {
            Zone::N | Zone::S => "ns-resize",
            Zone::E | Zone::W => "ew-resize",
            Zone::NE | Zone::SW => "nesw-resize",
            Zone::NW | Zone::SE => "nwse-resize",
            _ => "left_ptr",
        }
    }

    /// S14-139/140/171: re-dress every cursor live after a
    /// theme and/or size change. The old code re-dressed the
    /// root only (and only on a theme-name change), so frames,
    /// shell windows and running apps kept the old theme/size
    /// until a hover-zone change or restart.
    ///
    /// Every Markhor surface that sets a cursor does it via
    /// CursorTheme::apply, which records the logical name in
    /// `_MARKHOR_CURSOR`; walk the window tree and re-apply
    /// that same name at the new theme/size, so a text field
    /// keeps its I-beam and a resize edge keeps its arrows.
    /// Managed clients/frames/grips without the property get
    /// their zone/default cursor. Other windows (panel,
    /// control centre, menus...) never set a cursor and
    /// inherit the root's, so re-dressing the root covers
    /// them. A foreign app that set a contextual cursor
    /// without the property gets left_ptr until its next
    /// motion re-asserts its own — theme/size still apply
    /// live, which is the audit requirement.
    fn redress_cursors(&mut self) {
        let theme_name = self.theme.theme.cursor_theme.clone();
        let size = self.theme.theme.cursor_size.max(1);
        if theme_name != self.cursor_theme_name {
            self.cursors = markhor_x11::CursorTheme::load(&theme_name);
            self.cursor_theme_name = theme_name.clone();
        }
        self.cursor_size_applied = self.theme.theme.cursor_size;
        // Next motion re-asserts the hover zone at the new
        // theme/size instead of trusting the stale guard.
        self.hover_cursor = None;
        self.cursors.apply(&self.conn, self.root, "left_ptr", size as u32, &self.atoms);
        // Breadth-first walk of the whole tree (shell windows
        // are root children, clients sit under frames).
        let mut queue: Vec<(Window, u32)> = vec![(self.root, 0)];
        let mut seen: HashSet<Window> = HashSet::new();
        let mut dressed = 0usize;
        while let Some((parent, depth)) = queue.pop() {
            if depth > 6 || seen.len() > 1024 {
                continue;
            }
            let Ok(cookie) = self.conn.query_tree(parent) else { continue };
            let Ok(tree) = cookie.reply() else { continue };
            for win in tree.children {
                if !seen.insert(win) {
                    continue;
                }
                queue.push((win, depth + 1));
                let recorded = markhor_x11::get_text_property(
                    &self.conn, win, self.atoms.markhor_cursor, &self.atoms)
                    .filter(|n| !n.is_empty()
                        && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
                let name: Option<String> = recorded.or_else(|| {
                    if let Some((_, zone)) = self.grip_of.get(&win) {
                        Some(self.zone_cursor(*zone).to_string())
                    } else if self.frame_of.contains_key(&win)
                        || self.clients.contains_key(&win)
                    {
                        Some("left_ptr".to_string())
                    } else {
                        None // inherits root/parent: already live
                    }
                });
                if let Some(name) = name {
                    self.cursors.apply(&self.conn, win, &name, size as u32, &self.atoms);
                    dressed += 1;
                }
            }
        }
        println!("CURSOR_THEME_LIVE {}", self.cursor_theme_name);
        println!("CURSOR_LIVE theme={} size={} windows={}",
            self.cursor_theme_name, size, dressed);
    }

    fn traffic_hit(&self, c: &Client, fx: i32, fy: i32) -> Option<usize> {
        if c.csd { return None; }
        let m = &self.theme.metrics;
        if c.fullscreen || fy < 0 || fy >= self.titlebar() {
            return None;
        }
        let d = m.traffic_diameter;
        let order = window_controls_order(m);
        let cluster_w = traffic_cluster_w(m);
        let origin = if m.window_controls_side == "right" {
            (c.w as i32 - cluster_w).max(0)
        } else { 0 };
        for (slot, &btn) in order.iter().enumerate() {
            let cx = origin + m.traffic_margin + d / 2 + slot as i32 * (d + m.traffic_gap);
            // R222: hit target fills the pitch / titlebar
            // height (was diameter+4 = 16px): neighbouring
            // targets meet but never overlap.
            if (fx - cx).abs() * 2 <= d + m.traffic_gap
                && (fy - self.titlebar() / 2).abs() * 2 <= self.titlebar() {
                return Some(btn);
            }
        }
        None
    }

    fn handle_button_press(&mut self, frame: Window, root_x: i32, root_y: i32, event_x: i32, event_y: i32, alt: bool) {
        let Some(&win) = self.frame_of.get(&frame) else { return };
        let c = match self.clients.get(&win) {
            Some(c) => c.clone(),
            None => return,
        };
        self.focus(win);
        if let Some(hit) = self.traffic_hit(&c, event_x, event_y) {
            match hit {
                0 => self.close_client(win),
                1 => self.set_minimised(win, true),
                _ => {
                    // Batch 3 mac semantics: green = full
                    // screen, Option(Alt)+green = zoom.
                    match wmcore::green_action(alt, c.maximised, c.fullscreen) {
                        wmcore::GreenAction::Fullscreen(on) => self.set_fullscreen(win, on),
                        wmcore::GreenAction::Zoom(on) => self.set_maximised(win, on),
                    }
                }
            }
            return;
        }
        let zone = self.zone_at(&c, event_x, event_y);
        // Double-click on the titlebar toggles maximise. The
        // interval is the double_click_ms metrics token (v0.0.8),
        // set in Settings → Mouse & Trackpad and read live.
        let now = now_ms();
        if zone == Zone::Titlebar {
            let (lt, lx, ly) = self.last_click;
            if now - lt < self.theme.metrics.double_click_ms as u64 && (root_x - lx).abs() < 6 && (root_y - ly).abs() < 6 {
                let on = !c.maximised;
                self.set_maximised(win, on);
                self.last_click = (0, 0, 0);
                return;
            }
        }
        self.last_click = (now, root_x, root_y);
        match zone {
            Zone::Titlebar => {
                self.drag = Drag::Move {
                    win,
                    dx: root_x - c.x,
                    dy: root_y - c.y,
                    was_max: c.maximised,
                    start_x: root_x,
                };
            }
            Zone::Client => {}
            z => {
                self.drag = Drag::Resize {
                    win,
                    zone: z,
                    sx: root_x,
                    sy: root_y,
                    geo: (c.x, c.y, c.w, c.h),
                };
                let name = self.zone_cursor(z);
                let size = self.theme.theme.cursor_size;
                let frame_id = c.frame;
                self.cursors.apply(&self.conn, frame_id, name, size as u32, &self.atoms);
            }
        }
    }

    fn handle_motion(&mut self, root_x: i32, root_y: i32) {
        match &self.drag {
            Drag::Move { win, dx, dy, was_max, start_x } => {
                let (win, dx, dy, was_max, start_x) = (*win, *dx, *dy, *was_max, *start_x);
                if let Some(mut c) = self.clients.get(&win).cloned() {
                    if was_max && (root_x - start_x).abs() > 8 {
                        // Dragging a maximised window un-maximises it,
                        // keeping the pointer's relative titlebar position.
                        let rel = (root_x - c.x) as f64 / c.w.max(1) as f64;
                        self.set_maximised(win, false);
                        if let Some(nc) = self.clients.get(&win).cloned() {
                            c = nc;
                            let new_dx = (c.w as f64 * rel) as i32;
                            self.drag = Drag::Move {
                                win,
                                dx: new_dx,
                                dy,
                                was_max: false,
                                start_x: root_x,
                            };
                            c.x = root_x - new_dx;
                            // dy is pointer-minus-client-y, so
                            // this keeps the pointer exactly
                            // where it grabbed (WM titlebar:
                            // dy negative; CSD headerbar: dy
                            // inside the client).
                            c.y = (root_y - dy).max(self.workarea().1 + self.tb_for(&c));
                            self.clients.insert(win, c);
                            self.layout(win);
                            return;
                        }
                    }
                    if c.tiled.is_some() && (root_x - start_x).abs() > 8 {
                        // S2-015: dragging a tiled window untiles it
                        // at its saved size under the pointer.
                        if let Some((_, _, ww, hh)) = c.restore.exit_normal_state() { c.w = ww; c.h = hh; }
                        c.tiled = None;
                        let ndx = (c.w as i32 / 2).min(root_x.max(0));
                        self.drag = Drag::Move { win, dx: ndx, dy, was_max: false, start_x: root_x };
                        c.x = root_x - ndx;
                        c.y = (root_y - dy).max(self.workarea().1 + self.tb_for(&c));
                        self.clients.insert(win, c); self.layout(win); return;
                    }
                    if !c.maximised && !c.fullscreen {
                        c.x = root_x - dx;
                        c.y = root_y - dy;
                        // Never lose a window off-screen: frame top
                        // stays below the menu bar, at least a
                        // grabbable strip stays on every side.
                        let (wax, way, waw, wah) = self.workarea();
                        c.x = c.x.clamp(wax - c.w as i32 + 80, wax + waw as i32 - 80);
                        c.y = c.y.clamp(way + self.tb_for(&c), way + wah as i32 - 12);
                        let can_tile = !c.maximised && !c.fullscreen && !c.csd;
                        self.clients.insert(win, c);
                        self.layout_drag(win);
                        // R265: tiling preview follows the zone.
                        let zone = if can_tile {
                            wmcore::drag_tile_zone(root_x, root_y, self.workarea())
                        } else { None };
                        self.update_tile_preview(zone, win);
                    }
                }
            }
            Drag::Resize { win, zone, sx, sy, geo } => {
                let (win, zone, sx, sy, geo) = (*win, *zone, *sx, *sy, *geo);
                if let Some(mut c) = self.clients.get(&win).cloned() {
                    let (gx, gy, gw, gh) = geo;
                    let dxr = root_x - sx;
                    let dyr = root_y - sy;
                    let (mut nx, mut ny, mut nw, mut nh) = (gx, gy, gw as i32, gh as i32);
                    match zone {
                        Zone::E => nw = gw as i32 + dxr,
                        Zone::W => {
                            nw = gw as i32 - dxr;
                            nx = gx + dxr;
                        }
                        Zone::S => nh = gh as i32 + dyr,
                        Zone::N => {
                            nh = gh as i32 - dyr;
                            ny = gy + dyr;
                        }
                        Zone::SE => {
                            nw = gw as i32 + dxr;
                            nh = gh as i32 + dyr;
                        }
                        Zone::SW => {
                            nw = gw as i32 - dxr;
                            nx = gx + dxr;
                            nh = gh as i32 + dyr;
                        }
                        Zone::NE => {
                            nw = gw as i32 + dxr;
                            nh = gh as i32 - dyr;
                            ny = gy + dyr;
                        }
                        Zone::NW => {
                            nw = gw as i32 - dxr;
                            nx = gx + dxr;
                            nh = gh as i32 - dyr;
                            ny = gy + dyr;
                        }
                        _ => {}
                    }
                    // Clamp to ICCCM hints; keep position anchored when the
                    // west/north edge is clamped.
                    // i64 + wmcore: a negative raw size used to
                    // wrap to ~4e9 and clamp to u32::MAX.
                    let (clamped_w, clamped_h) = self.clamp_for(&c, nw as i64, nh as i64);
                    if matches!(zone, Zone::W | Zone::NW | Zone::SW) {
                        nx = gx + (gw as i32 - clamped_w as i32);
                    }
                    if matches!(zone, Zone::N | Zone::NW | Zone::NE) {
                        ny = gy + (gh as i32 - clamped_h as i32);
                    }
                    c.x = nx;
                    c.y = ny;
                    c.w = clamped_w;
                    c.h = clamped_h;
                    c.maximised = false;
                    self.clients.insert(win, c);
                    self.layout_drag(win);
                }
            }
            Drag::None => {}
        }
    }

    fn switch_desktop(&mut self, n: u32) {
        if let Some(c) = &mut self.comp {
            c.request_full();
        }
        if n >= self.desktops || n == self.current_desktop {
            return;
        }
        // v0.1.4 stage 2 Places slide: direction from the
        // Place order; a switch mid-slide finishes the old
        // one first (settled geometry is the invariant).
        if self.switch_anim.is_some() {
            if let Some(a) = self.switch_anim.take() {
                for (w, frame, _) in &a.outgoing {
                    self.ignore_unmap.insert(*w);
                    let _ = self.conn.unmap_window(*frame);
                }
                for (w, _, _) in &a.incoming { self.layout(*w); }
            }
        }
        let dir = if n > self.current_desktop { 1 } else { -1 };
        let old_desktop = self.current_desktop;
        self.current_desktop = n;
        markhor_x11::set_cardinal(&self.conn, self.root, self.atoms.net_current_desktop, &[n]);
        self.refresh_wallpaper(false);
        let dur = self.theme.metrics.motion_ms_perf(MotionKind::Workspace, self.reduced());
        let mut incoming: Vec<(Window, Window, i32)> = Vec::new();
        let mut outgoing: Vec<(Window, Window, i32)> = Vec::new();
        let wins: Vec<Window> = self.clients.keys().copied().collect();
        for w in wins {
            let c = match self.clients.get(&w) {
                Some(c) => c.clone(),
                None => continue,
            };
            self.ignore_unmap.insert(w);
            if c.desktop == n {
                if !c.minimised {
                    let _ = self.conn.map_window(c.frame);
                    let _ = self.conn.map_window(c.win);
                    incoming.push((w, c.frame, c.x));
                }
            } else if dur > 0 && c.desktop == old_desktop && !c.minimised {
                outgoing.push((w, c.frame, c.x)); // slides out, unmapped at settle
            } else {
                let _ = self.conn.unmap_window(c.frame);
            }
        }
        if dur > 0 && (!incoming.is_empty() || !outgoing.is_empty()) {
            let (sw, _) = markhor_x11::screen_size(&self.conn, self.screen);
            let dist = sw as f64 * self.theme.metrics.effective_intensity().clamp(0.0, 1.0);
            self.switch_anim = Some(SwitchAnim {
                start: std::time::Instant::now(), dur_ms: dur,
                dir, dist, frames: 0, incoming, outgoing });
            self.tick_switch(); // first frame: incoming off-screen, no flash
        }
        // Focus the topmost window of the new desktop.
        let target = self
            .stacking
            .iter()
            .rev()
            .find(|w| {
                self.clients
                    .get(w)
                    .map(|c| c.desktop == n && !c.minimised && !c.background)
                    .unwrap_or(false)
            })
            .copied();
        self.sync_all_grips();
        if let Some(t) = target {
            self.focus(t);
        } else {
            self.active = None;
            markhor_x11::set_window_list(&self.conn, self.root, self.atoms.net_active_window, &[0]);
            self.focus_desktop("empty-place");
            self.publish_clients();
        }
        if let Some(c) = &mut self.comp {
            c.dirty = true;
        }
        let _ = self.conn.flush();
    }

    /// Item N6: Mission Deck "+" — grow the Space count
    /// (cap 16, the macOS practical limit) and republish
    /// _NET_NUMBER_OF_DESKTOPS.
    fn publish_desktop_names(&self) {
        let names = (0..self.desktops).map(place_name).collect::<Vec<_>>().join("\0");
        let _ = self.conn.change_property(
            PropMode::REPLACE, self.root, self.atoms.net_desktop_names,
            self.atoms.utf8_string, 8, names.len() as u32, names.as_bytes());
    }

    fn add_desktop(&mut self) {
        if self.desktops >= 16 {
            return;
        }
        self.desktops += 1;
        markhor_x11::set_cardinal(&self.conn, self.root, self.atoms.net_number_of_desktops, &[self.desktops]);
        self.publish_desktop_names();
        wm_cfg_set("places_count", serde_json::json!(self.desktops)); self.publish_workarea();
        println!("MC_SPACE_ADDED count={}", self.desktops);
        markhor_core::log("markhor-wm", &format!("MC_SPACE_ADDED count={}", self.desktops));
        let _ = self.conn.flush();
    }

    /// Item N6: remove an EMPTY, non-current Place from Mission
    /// Control. Windows on later Places shift down one index
    /// (their _NET_WM_DESKTOP is republished); the current
    /// desktop index shifts too when it sat after the removed
    /// one. Refuses quietly when the Space is occupied, is the
    /// current one, or is the last Space.
    fn remove_desktop(&mut self, d: u32) {
        if self.desktops <= 1 || d >= self.desktops || d == self.current_desktop {
            return;
        }
        if self.clients.values().any(|c| c.desktop == d) {
            return;
        }
        let wins: Vec<Window> = self.clients.keys().copied().collect();
        for w in wins {
            if let Some(mut c) = self.clients.get(&w).cloned() {
                if c.desktop > d {
                    c.desktop -= 1;
                    markhor_x11::set_cardinal(&self.conn, w, self.atoms.net_wm_desktop, &[c.desktop]);
                    self.clients.insert(w, c);
                }
            }
        }
        if self.current_desktop > d {
            self.current_desktop -= 1;
            markhor_x11::set_cardinal(&self.conn, self.root, self.atoms.net_current_desktop, &[self.current_desktop]);
        }
        self.desktops -= 1;
        markhor_x11::set_cardinal(&self.conn, self.root, self.atoms.net_number_of_desktops, &[self.desktops]);
        // v0.0.229: per-Place wallpaper overrides shift
        // with their windows (they used to stay behind
        // and silently rebind to the wrong Space).
        let mut store = markhor_theme::wallpaper::Store::load();
        if store.remove_space(d as usize) {
            let _ = store.save();
        }
        self.refresh_wallpaper(false);
        self.publish_clients();
        self.publish_desktop_names();
        wm_cfg_set("places_count", serde_json::json!(self.desktops)); self.publish_workarea();
        println!("MC_SPACE_REMOVED index={} count={}", d, self.desktops);
        markhor_core::log("markhor-wm", &format!("MC_SPACE_REMOVED index={} count={}", d, self.desktops));
        let _ = self.conn.flush();
    }

    fn move_to_desktop(&mut self, win: Window, n: u32) {
        if n >= self.desktops {
            return;
        }
        let Some(mut c) = self.clients.get(&win).cloned() else { return };
        c.desktop = n;
        markhor_x11::set_cardinal(&self.conn, win, self.atoms.net_wm_desktop, &[n]);
        self.clients.insert(win, c.clone());
        if n != self.current_desktop {
            self.ignore_unmap.insert(win);
            let _ = self.conn.unmap_window(c.frame);
            // R7: moving the active window away must not
            // leave focus/active on the unmapped frame.
            if self.active == Some(win) {
                self.active = None;
                self.focus_fallback("moved-to-other-place");
            }
        } else if !c.minimised {
            // R7: moving a window TO the current Place shows
            // it (it stayed unmapped before).
            let _ = self.conn.map_window(c.frame);
            let _ = self.conn.map_window(c.win);
            self.focus(win);
        }
        self.sync_grips(win);
        self.publish_clients();
    }

    /// Hot-corner actions from corners.toml (Settings → Desktop &
    /// Dock): [top-left, top-right, bottom-left, bottom-right],
    /// each "none" | "mission-control" | "launchpad" |
    /// "notification-center" | "lock-screen" | "show-desktop".
    /// Read on every poll so Settings changes apply live.
    fn corner_actions() -> [String; 4] {
        let v = markhor_core::read_toml_json(&markhor_core::config_file("corners.toml"));
        let get = |k: &str| {
            v.get(k)
                .and_then(|x| x.as_str())
                .unwrap_or("none")
                .to_string()
        };
        [
            get("top_left"),
            get("top_right"),
            get("bottom_left"),
            get("bottom_right"),
        ]
    }

    fn fire_hot_corner(&mut self, idx: usize, action: &str) {
        println!("HOT_CORNER {} {}", idx, action);
        markhor_core::log("markhor-wm", &format!("HOT_CORNER {} {}", idx, action));
        match action {
            "mission-control" => self.toggle_mission_control(),
            // Batch 9 keyboard equivalents for trackpad
            // gestures X11/libinput cannot deliver.
            "app-expose" => {
                if let Some(w) = self.active {
                    self.open_app_expose(w);
                } else {
                    self.toggle_mission_control();
                }
            }
            "show-desktop" => self.toggle_show_desktop(),
            "stage-manager" => {
                let on = !self.stage_manager;
                self.set_stage_manager(on);
            }
            "control-center" => {
                if markhor_ipc::call("control",
                    &serde_json::json!({"cmd": "toggle"})).is_err() {
                    markhor_core::apps::launch(
                        &["markhor-control".to_string(), "gui".to_string()]);
                }
            }
            "space-prev" => {
                let n = (self.current_desktop + self.desktops - 1)
                    % self.desktops;
                self.switch_desktop(n);
            }
            "space-next" => {
                let n = (self.current_desktop + 1) % self.desktops;
                self.switch_desktop(n);
            }
            "launchpad" => {
                let _ = markhor_ipc::call("launcher", &serde_json::json!({"cmd": "launchpad"}));
            }
            "notification-center" => {
                let _ = markhor_ipc::call("notify", &serde_json::json!({"cmd": "toggle-center"}));
            }
            "lock-screen" => {
                let _ = std::process::Command::new("markhor-lock")
                    .stdin(std::process::Stdio::null())
                    .spawn();
            }
            _ => {}
        }
    }

    /// Show Desktop (hot corner / future menu entry): minimise
    /// every visible window on this desktop; triggering again
    /// restores exactly the set it minimised.
    fn toggle_show_desktop(&mut self) {
        if !self.show_desktop_set.is_empty() {
            let set = std::mem::take(&mut self.show_desktop_set);
            for w in set {
                // R11: restore only windows still minimised on
                // this Place. A window the user restored and
                // re-minimised by hand, moved to another Place,
                // or closed since must not be resurrected here.
                let restore = self.clients.get(&w)
                    .map(|c| c.minimised && c.desktop == self.current_desktop)
                    .unwrap_or(false);
                if restore {
                    self.set_minimised(w, false);
                }
            }
            return;
        }
        let wins: Vec<Window> = self
            .clients
            .iter()
            // R11: background palettes, always-on-top overlays
            // and fullscreen windows are not "the desktop's
            // windows" — minimising them stranded palettes and
            // fought the overlay/fullscreen stacking rules.
            .filter(|(_, c)| !c.minimised && c.desktop == self.current_desktop
                    && !c.background && !c.above && !c.fullscreen)
            .map(|(w, _)| *w)
            .collect();
        for w in &wins {
            self.set_minimised(*w, true);
        }
        self.show_desktop_set = wins;
    }

    fn toggle_mission_control(&mut self) {
        if self.mc.is_some() {
            self.close_mission_control();
        } else {
            self.open_mission_control();
        }
    }

    /// Batch 5 App Exposé: Mission Deck filtered to one
    /// app's windows (Dock right-click "Show All Windows").
    fn open_app_expose(&mut self, win: Window) {
        let class = self.clients.get(&win).map(|c| {
            if c.class.is_empty() { c.instance.to_lowercase() } else { c.class.to_lowercase() }
        });
        if self.mc.is_some() {
            self.close_mission_control();
        }
        self.open_mission_control();
        if let Some(mc) = &mut self.mc {
            mc.filter_class = class.clone();
        }
        println!("WM_APP_EXPOSE class={}", class.as_deref().unwrap_or(""));
        self.draw_mission_control();
    }

    fn open_mission_control(&mut self) {
        let open_t0 = std::time::Instant::now();
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        // v0.0.7: snapshot the composited desktop BEFORE the MC window
        // exists — the blurred copy becomes the frosted backdrop and
        // the sharp copy provides the live window thumbnails (the old
        // post-present XRender composite raced the server's backing
        // pixmap replacement and markhor-* windows showed placeholder
        // icons instead of their content).
        let snap = markhor_render::snapshot_overlay(
            &self.conn,
            self.screen,
            markhor_render::overlay_window(&self.conn, self.root, &self.atoms),
        );
        // S3-002: compositor-off has no overlay snapshot, but
        // GetImage on the root/frames works fine before the Deck
        // maps (occluded regions of a frame may be stale on the
        // bare server -- real pixels, honestly not composited).
        let snap = snap.or_else(|| markhor_render::capture_window(&self.conn, self.root, sw as u32, sh as u32));
        let (bg, mut thumbs) = match &snap {
            Some(s) => {
                // r300fix batch3: keep the backdrop at
                // blur resolution; paint scales it up
                // (was full-screen upscale before map).
                let bg = markhor_render::blur_surface_small(s, sw as i32, sh as i32, self.theme.metrics.blur_divisor);
                let mut thumbs = std::collections::HashMap::new();
                for w in &self.stacking {
                    if let Some(c) = self.clients.get(w) {
                        if !c.minimised {
                            // Per-window GetImage of the FRAME (frame
                            // decorations + client): the window's own
                            // pixels, correct under overlap — a
                            // snapshot crop is not.
                            let fh = c.h + self.tb_for(c) as u32;
                            if let Some(mut t) = markhor_render::capture_window(&self.conn, c.frame, c.w, fh) {
                                // Depth-24 client in a 32-bit frame:
                                // GetImage alpha=0 -> ghost thumbnail.
                                if let Ok(mut d) = t.data() { for px in d.chunks_exact_mut(4) { px[3] = 255; } }
                                thumbs.insert(*w, t);
                            }
                        }
                    }
                }
                (Some(bg), thumbs)
            }
            None => (None, std::collections::HashMap::new()),
        };
        let _ = &mut thumbs;
        let win = match markhor_x11::create_window(
            &self.conn,
            self.root,
            0,
            0,
            sw,
            sh,
            EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION | EventMask::KEY_PRESS | EventMask::EXPOSURE,
            true,
        ) {
            Ok(w) => w,
            Err(_) => return,
        };
        markhor_x11::set_str_property(&self.conn, win, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), "markhor-mission-control");
        let _ = self.conn.map_window(win);
        let _ = self.conn.set_input_focus(InputFocus::PARENT, win, Time::CURRENT_TIME);
        // macOS keeps the menu bar and the Dock visible in Mission
        // Control: restack the panel and dock windows above the MC
        // window (the compositor paints in tree/stacking order).
        {
            // Cached shell ids; refresh only when a cached
            // id left the tree (panel/dock restart).
            let children: Vec<Window> = match self.conn.query_tree(self.root) {
                Ok(cookie) => cookie.reply().map(|r| r.children).unwrap_or_default(),
                Err(_) => Vec::new(),
            };
            if self.shell_wins.is_empty()
                || self.shell_wins.iter().any(|w| !children.contains(w)) {
                self.shell_wins = children.iter().copied().filter(|child| {
                    let name = markhor_x11::get_text_property(
                        &self.conn, *child, AtomEnum::WM_NAME.into(), &self.atoms,
                    ).unwrap_or_default();
                    name == "markhor-panel" || name == "markhor-dock"
                }).collect();
            }
            for child in self.shell_wins.clone() {
                let _ = self.conn.configure_window(
                    child,
                    &ConfigureWindowAux::new()
                        .sibling(win)
                        .stack_mode(StackMode::ABOVE),
                );
            }
        }
        let entrance = markhor_appkit::Entrance::new_perf(
            &self.theme.metrics,
            markhor_theme::MotionKind::MissionDeck,
            self.reduced(),
        );
        println!("ENTRANCE kind=mission-control dur_ms={}", entrance.duration_ms());
        markhor_core::log("markhor-wm", &format!("ENTRANCE kind=mission-control dur_ms={}", entrance.duration_ms()));
        self.mc = Some(McState {
            entrance,
            win,
            tiles: Vec::new(),
            pills: Vec::new(),
            bg,
            thumbs,
            hover_tile: None,
            hover_pill: None,
            add_pill: None,
            press: None,
            drag: None,
            closed: std::collections::HashSet::new(),
            scene: markhor_render::scene::Scene::new(),
            prev_alpha: 0.0,
            exposes: 0,
            filter_class: None,
            sel: self.active,
            thumb_gen: 0,
            thumbs_at: std::time::Instant::now(),
        });
        self.draw_mission_control();
        if let Some(mc) = &mut self.mc { mc.entrance.restart(); mc.prev_alpha = 0.0; }
        if let Some(c) = &mut self.comp {
            c.request_full();
        }
        self.arm_settle(Some(win));
        let _ = self.conn.flush();
        println!("MC_OPEN ms={} thumbs={}", open_t0.elapsed().as_millis(),
            self.mc.as_ref().map(|m| m.thumbs.len()).unwrap_or(0));
    }

    fn close_mission_control(&mut self) {
        if let Some(c) = &mut self.comp {
            c.request_full();
        }
        if let Some(mc) = self.mc.take() {
            let _ = self.conn.destroy_window(mc.win);
            // The veil covered the corner triangles; refresh the
            // grips' retained pixels now it is gone.
            self.sync_all_grips();
            // The MC window held focus; destroying it left
            // focus on the root and the active app deaf.
            match self.active.filter(|a| self.clients.contains_key(a)) {
                Some(a) => self.focus(a),
                None => self.focus_fallback("mission-deck-closed"),
            }
            let _ = self.conn.flush();
        }
    }

    /// v0.0.41 retained-scene Mission Deck. Nodes: 1
    /// backdrop (blurred snapshot + dim, full-strength from
    /// the first entrance frame as before), per-tile shadow +
    /// tile (thumbnail/icon + label), per-tile hover badge
    /// (added/removed on hover — the tile raster stays
    /// cached), drag thumbnail (moves cached), per-Place
    /// pill + hover badge, "+" pill, empty-Space text.
    /// Entrance: tile/pill nodes carry the fade as scene
    /// opacity and the rise as rounded bounds offset, and
    /// entrance frames present via changed-block diff (as
    /// Control Hub v0.0.38); settled hover/drag/add/remove
    /// repaint and present only the affected nodes; unchanged
    /// redraws present 0. Named deltas: entrance offset
    /// rounded to whole pixels, tile/pill label text grayscale
    /// AA on transparent retained rasters.
    fn draw_mission_control(&mut self) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let Some(mc_win) = self.mc.as_ref().map(|m| m.win) else { return };
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let gen = self.theme.generation;
        let reduced = self.reduced();
        // Collect tiles for the current desktop.
        let wins: Vec<(Window, String, String, String)> = self
            .stacking
            .iter()
            .filter_map(|w| {
                self.clients.get(w).and_then(|c| {
                    // R24: background palettes (skip-taskbar)
                    // are not Deck tiles; class/instance come
                    // from the stored Client — this ran two X
                    // round-trips per tile per entrance frame.
                    if c.background {
                        return None;
                    }
                    let filter = self.mc.as_ref().and_then(|s| s.filter_class.clone());
                    let class_ok = filter.as_ref().map(|f| {
                        c.class.to_lowercase() == *f || c.instance.to_lowercase() == *f
                    }).unwrap_or(true);
                    if class_ok && !self.mc.as_ref().map(|s| s.closed.contains(w)).unwrap_or(false) {
                        let class = c.class.clone();
                    let instance = c.instance.clone();
                        // S3-003: all Places; other-Place tiles say so.
                        let title = if c.desktop == self.current_desktop { c.title.clone() }
                            else { format!("{} — {}", c.title, place_name(c.desktop)) };
                        Some((*w, title, class.to_lowercase(), instance.to_lowercase()))
                    } else {
                        None
                    }
                })
            })
            .collect();
        if std::env::var("MARKHOR_WM_DEBUG").is_ok() {
            markhor_core::log("markhor-wm", &format!("MC_DRAW wins={} thumbs={}", wins.len(), self.mc.as_ref().map(|s| s.thumbs.len()).unwrap_or(0)));
        }
        // Clone the snapshot handles out of McState (ImageSurface
        // is refcounted; the borrow of self.mc cannot span the
        // &mut self icon drawing below).
        let mc_bg = self.mc.as_ref().and_then(|s| s.bg.clone());
        let mc_thumbs: std::collections::HashMap<Window, cairo::ImageSurface> =
            self.mc.as_ref().map(|s| s.thumbs.clone()).unwrap_or_default();
        let mc_hover_tile = self.mc.as_ref().and_then(|s| s.hover_tile);
        let mc_sel = self.mc.as_ref().and_then(|s| s.sel);
        let mc_thumb_gen = self.mc.as_ref().map(|s| s.thumb_gen).unwrap_or(0);
        // Miniature window rects per Place for the Space
        // thumbnail cards: (desktop, x, y, w, h) in screen px.
        let space_wins: Vec<(u32, i32, i32, u32, u32)> = self.clients.values()
            .filter(|c| !c.background && !c.minimised)
            .map(|c| (c.desktop, c.x, c.y, c.w, c.h)).collect();
        let mc_hover_pill = self.mc.as_ref().and_then(|s| s.hover_pill);
        let mc_drag = self.mc.as_ref().and_then(|s| s.drag);
        let prev_alpha = self.mc.as_ref().map(|s| s.prev_alpha).unwrap_or(0.0);
        // v0.0.19 entrance: tiles/pills fade + rise into place;
        // backdrop is full-strength from frame 1, geometry/hits
        // are final throughout, Reduce Motion = settled instantly.
        let (mc_alpha, mc_offset) = match self.mc.as_ref() {
            Some(s) if m.animations_on() => { s.entrance.note_frame(); (s.entrance.alpha(), s.entrance.offset(&m)) }
            _ => (1.0, 0.0),
        };
        // Snap the ease-out tail to settled: alpha 0.999x ->
        // 1.0 is invisible, but as a scene opacity change it
        // damages every tile/pill bound and was charged to the
        // first hover (270,264px presented for a 22x22 badge).
        let (mc_alpha, mc_offset) = if mc_alpha > 0.999 {
            (1.0, 0.0)
        } else {
            (mc_alpha, mc_offset)
        };
        let off_i = mc_offset.round() as i32;
        // Geometry (unchanged from the pre-scene layout).
        let label_h = ((m.font_size * 1.8).ceil() as i32 + 10).max(30);
        let (card_w, card_h) = mc_space_card(self.desktops as i32, sw as i32);
        let top = m.panel_height + 10 + card_h + 16;
        let (cols, tile_w, tile_h, gap) = deck_grid(wins.len() as i32,
            sw as i32 - 48, (sh as i32 - top - 24).max(80), label_h);
        let rows = ((wins.len() as i32 + cols - 1) / cols).max(1);
        let grid_w = cols * tile_w + (cols - 1) * gap;
        let grid_h = rows * (tile_h + label_h) + (rows - 1) * gap;
        let gx = ((sw as i32 - grid_w) / 2).max(8);
        let gy = (top + ((sh as i32 - top - grid_h) / 2).max(0)).max(top);
        let mut tiles: Vec<(i32, i32, i32, i32, Window)> = Vec::new();
        for (i, (w, _, _, _)) in wins.iter().enumerate() {
            let cx = gx + (i as i32 % cols) * (tile_w + gap);
            let cy = gy + (i as i32 / cols) * (tile_h + label_h + gap);
            tiles.push((cx, cy, tile_w, tile_h, *w));
        }
        // Places strip across the TOP (macOS position), just
        // under the menu bar which stays visible.
        let (pill_w, pill_h) = (card_w, card_h);
        let pill_y = m.panel_height + 10;
        let add_w = 44;
        let total = self.desktops as i32 * pill_w + (self.desktops as i32 - 1) * 10 + 10 + add_w;
        let mut px = (sw as i32 - total) / 2;
        let mut pills: Vec<(i32, i32, i32, i32, u32)> = Vec::new();
        for d in 0..self.desktops {
            pills.push((px, pill_y, pill_w, pill_h, d));
            px += pill_w + 10;
        }
        let add_pill: Option<(i32, i32, i32, i32)> =
            if self.desktops < 16 { Some((px, pill_y, add_w, pill_h)) } else { None };
        let desktops = self.desktops;
        let current_desktop = self.current_desktop;
        let empty_desktops: std::collections::HashSet<u32> = (0..desktops)
            .filter(|d| !self.clients.values().any(|c| c.desktop == *d))
            .collect();

        let ver = |tag: &str, extra: &dyn Fn(&mut VersionBuilder)| -> u64 {
            let mut v = VersionBuilder::new();
            v.str(tag).u64(gen).str(&t.mode);
            extra(&mut v);
            v.finish()
        };
        let shadow_mg = if reduced { 0 } else { markhor_render::popup_margin(&m) };
        let mut specs: Vec<NodeSpec> = Vec::new();
        specs.push(NodeSpec::new(
            1,
            Bounds::new(0, 0, sw as i32, sh as i32),
            ver("mc-backdrop", &|v: &mut VersionBuilder| {
                v.bool(mc_bg.is_some());
            }),
        ));
        // Tile shadows first (under every tile), then tiles.
        for (cx, cy, _, _, w) in &tiles {
            if shadow_mg > 0 {
                specs.push(
                    NodeSpec::new(
                        0x3000_0000 + *w as u64,
                        Bounds::new(cx - shadow_mg, cy - shadow_mg + off_i, tile_w + 2 * shadow_mg, tile_h + 2 * shadow_mg),
                        ver("mc-shadow", &|_| {}),
                    )
                    .with_opacity(mc_alpha),
                );
            }
        }
        for (i, (cx, cy, _, _, w)) in tiles.iter().enumerate() {
            let (_, title, class, instance) = &wins[i];
            let thumb_dims = mc_thumbs.get(w).map(|s| (s.width(), s.height()));
            specs.push(
                NodeSpec::new(
                    0x1000_0000 + *w as u64,
                    Bounds::new(*cx, cy + off_i, tile_w, tile_h + label_h),
                    ver("mc-tile", &|v: &mut VersionBuilder| {
                        v.str(title).str(class).str(instance).bool(reduced).u64(mc_thumb_gen)
                            // Live Calendar icon tile (no thumbnail).
                            .str(&markhor_render::dynamic_icon_version(class, ""));
                        match thumb_dims {
                            Some((tw, th)) => {
                                v.bool(true).i32(tw).i32(th);
                            }
                            None => {
                                v.bool(false);
                            }
                        }
                    }),
                )
                .with_opacity(mc_alpha),
            );
            if mc_sel == Some(*w) {
                specs.push(
                    NodeSpec::new(
                        0x4000_0000 + *w as u64,
                        Bounds::new(cx - 4, cy - 4 + off_i, tile_w + 8, tile_h + 8),
                        ver("mc-sel-ring", &|_| {}),
                    )
                    .with_opacity(mc_alpha),
                );
            }
            // Item N6: hovered tile grows a close badge (macOS
            // shows the × on hover in Mission Deck).
            if mc_hover_tile == Some(*w) && mc_drag.map(|d| d.0) != Some(*w) {
                specs.push(
                    NodeSpec::new(
                        0x2000_0000 + *w as u64,
                        Bounds::new(cx - 1, cy - 1 + off_i, 22, 22),
                        ver("mc-tile-badge", &|_| {}),
                    )
                    .with_opacity(mc_alpha),
                );
            }
        }
        if wins.is_empty() {
            specs.push(
                NodeSpec::new(
                    4,
                    Bounds::new(0, sh as i32 / 2 + off_i, sw as i32, m.font_size.ceil() as i32 + 8),
                    ver("mc-empty", &|_| {}),
                )
                .with_opacity(mc_alpha),
            );
        }
        // Item N6: the dragged thumbnail follows the pointer
        // (above its grid slot, below the Places strip — the
        // pre-scene paint order).
        if let Some((dw_win, off_x, off_y, cur_x, cur_y)) = mc_drag {
            if mc_thumbs.contains_key(&dw_win) {
                specs.push(
                    NodeSpec::new(
                        3,
                        Bounds::new(cur_x - off_x, cur_y - off_y + off_i, tile_w, tile_h),
                        ver("mc-drag", &|v: &mut VersionBuilder| {
                            v.u64(dw_win as u64);
                        }),
                    )
                    .with_opacity(mc_alpha),
                );
            }
        }
        for (px, py, pw, ph, d) in &pills {
            let active = *d == current_desktop;
            specs.push(
                NodeSpec::new(
                    200 + *d as u64,
                    Bounds::new(*px, py - off_i, *pw, *ph),
                    ver("mc-pill", &|v: &mut VersionBuilder| {
                        v.u64(*d as u64).bool(active)
                            .bool(mc_hover_pill == Some(*d))
                            .bool(mc_drag.is_some() && mc_hover_pill == Some(*d))
                            .u64(space_wins.iter().filter(|w| w.0 == *d).count() as u64)
                            .i32(pill_w).i32(pill_h);
                    }),
                )
                .with_opacity(mc_alpha),
            );
            if mc_hover_pill == Some(*d) && !active && empty_desktops.contains(d) {
                specs.push(
                    NodeSpec::new(
                        300 + *d as u64,
                        Bounds::new(px + pw - 12, py - 6 - off_i, 18, 18),
                        ver("mc-pill-badge", &|_| {}),
                    )
                    .with_opacity(mc_alpha),
                );
            }
        }
        if let Some((ax, ay, aw, ah)) = add_pill {
            specs.push(
                NodeSpec::new(2, Bounds::new(ax, ay - off_i, aw, ah), ver("mc-add-pill", &|_| {}))
                    .with_opacity(mc_alpha),
            );
        }

        let tile_by_id: std::collections::HashMap<u64, usize> = tiles
            .iter()
            .enumerate()
            .map(|(i, t)| (0x1000_0000 + t.4 as u64, i))
            .collect();
        let pill_by_id: std::collections::HashMap<u64, usize> =
            pills.iter().enumerate().map(|(i, p)| (200 + p.4 as u64, i)).collect();
        let icons = &mut self.icons;
        let painter = &mut |id, ctx: &cairo::Context, _nw, _nh| {
            let gray = |ctx: &cairo::Context| {
                let mut fo = cairo::FontOptions::new().unwrap();
                fo.set_antialias(cairo::Antialias::Gray);
                ctx.set_font_options(&fo);
            };
            match id {
                1 => {
                    // v0.0.7 backdrop: the blurred desktop
                    // snapshot, dimmed by the mc_dim_alpha token.
                    // Flat fill remains the no-compositor fallback.
                    if let Some(bg) = &mc_bg {
                        // Backdrop stored at blur resolution.
                        ctx.save().unwrap();
                        ctx.scale(sw as f64 / bg.width().max(1) as f64,
                                  sh as f64 / bg.height().max(1) as f64);
                        let pat = cairo::SurfacePattern::create(bg);
                        pat.set_filter(cairo::Filter::Bilinear);
                        let _ = ctx.set_source(&pat);
                        let _ = ctx.paint();
                        ctx.restore().unwrap();
                        markhor_render::set(ctx, Rgba(0.0, 0.0, 0.0, m.mc_dim_alpha));
                        ctx.rectangle(0.0, 0.0, sw as f64, sh as f64);
                        let _ = ctx.fill();
                    } else {
                        markhor_render::set(ctx, t.colors.c(&t.colors.background).with_alpha(0.92));
                        ctx.rectangle(0.0, 0.0, sw as f64, sh as f64);
                        let _ = ctx.fill();
                    }
                }
                2 => {
                    markhor_render::fill_rounded(ctx, 0.0, 0.0, add_w as f64, (pill_h - 22).max(1) as f64, m.radius_md, t.colors.c(&t.colors.surface).with_alpha(0.55));
                    markhor_render::stroke_rounded(ctx, 0.5, 0.5, add_w as f64 - 1.0, (pill_h - 22).max(1) as f64 - 1.0, m.radius_md, t.colors.c(&t.colors.border).with_alpha(0.6), 1.0);
                    gray(ctx);
                    // Ink-centred in the pill (owner screenshot
                    // round audit): the layout origin at y+3 put
                    // the glyph ink 12 px from the top of the
                    // 30 px pill and 8 from the bottom.
                    markhor_render::draw_text_box_vcenter(ctx, 0.0, 0.0, add_w as f64, (pill_h - 22).max(1) as f64, &m.font_family, m.font_size + 6.0, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "+", true);
                }
                3 => {
                    if let Some((dw_win, _, _, _, _)) = mc_drag {
                        if let Some(thumb) = mc_thumbs.get(&dw_win) {
                            let (tw0, th0) = (thumb.width() as f64, thumb.height() as f64);
                            let scale = (tile_w as f64 / tw0).min(tile_h as f64 / th0);
                            let (dw, dh) = (tw0 * scale, th0 * scale);
                            // Pre-scene position: thumbnail
                            // top-left at the grab-offset point.
                            let (dx, dy) = (0.0, 0.0);
                            ctx.save().unwrap();
                            markhor_render::rounded_rect(ctx, dx, dy, dw, dh, m.radius_md);
                            ctx.clip();
                            ctx.translate(dx, dy);
                            ctx.scale(scale, scale);
                            let _ = ctx.set_source_surface(thumb, 0.0, 0.0);
                            let _ = ctx.paint_with_alpha(0.9);
                            ctx.restore().unwrap();
                            markhor_render::stroke_rounded(ctx, dx, dy, dw, dh, m.radius_md, t.colors.c(&t.colors.accent), 2.0);
                        }
                    }
                }
                4 => {
                    gray(ctx);
                    markhor_render::draw_text_box(ctx, 0.0, 0.0, sw as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "No windows on this Place", true);
                }
                _ if id >= 0x4000_0000 => {
                    markhor_render::stroke_rounded(ctx, 2.0, 2.0,
                        (tile_w + 4) as f64, (tile_h + 4) as f64, m.radius_lg,
                        t.colors.c(&t.colors.accent), 3.0);
                }
                _ if id >= 0x3000_0000 => {
                    ctx.translate(shadow_mg as f64, shadow_mg as f64);
                    markhor_render::draw_shadow(ctx, &m, 0.0, 0.0, tile_w as f64, tile_h as f64, m.radius_lg);
                }
                _ if id >= 0x2000_0000 => {
                    // Close badge, node-local (badge centre 11,11).
                    markhor_render::set(ctx, Rgba(0.1, 0.1, 0.12, 0.85));
                    ctx.arc(11.0, 11.0, 11.0, 0.0, std::f64::consts::TAU);
                    let _ = ctx.fill();
                    markhor_render::set(ctx, Rgba(1.0, 1.0, 1.0, 1.0));
                    ctx.set_line_width(2.0);
                    ctx.move_to(6.0, 6.0);
                    ctx.line_to(16.0, 16.0);
                    ctx.move_to(16.0, 6.0);
                    ctx.line_to(6.0, 16.0);
                    let _ = ctx.stroke();
                }
                _ if id >= 0x1000_0000 => {
                    let Some(&i) = tile_by_id.get(&id) else { return };
                    let (w, title, class, instance) = &wins[i];
                    let icon_key = mc_icon_key(class, instance);
                    match mc_thumbs.get(w) {
                        Some(thumb) => {
                            // Live thumbnail: the window's real
                            // content (frame included) scaled to
                            // fit the tile, aspect preserved,
                            // rounded-corner clip.
                            let (tw0, th0) = (thumb.width() as f64, thumb.height() as f64);
                            let scale = (tile_w as f64 / tw0).min(tile_h as f64 / th0);
                            let (dw, dh) = (tw0 * scale, th0 * scale);
                            let dx = (tile_w as f64 - dw) / 2.0;
                            let dy = (tile_h as f64 - dh) / 2.0;
                            ctx.save().unwrap();
                            markhor_render::rounded_rect(ctx, dx, dy, dw, dh, m.radius_md);
                            ctx.clip();
                            ctx.translate(dx, dy);
                            ctx.scale(scale, scale);
                            let _ = ctx.set_source_surface(thumb, 0.0, 0.0);
                            let _ = ctx.paint();
                            ctx.restore().unwrap();
                            markhor_render::stroke_rounded(ctx, dx, dy, dw, dh, m.radius_md, t.colors.c(&t.colors.border).with_alpha(0.6), 1.0);
                            // Small correct app icon on the
                            // thumbnail (macOS Mission
                            // Control), bottom-left.
                            let (bx, by, bsz) = mc_badge_geom(dx, dy, dw, dh);
                            // Badge chip backing so a pale
                            // icon still reads on a pale
                            // thumbnail.
                            markhor_render::draw_shadow(ctx, &m, bx - 2.0, by - 2.0, bsz + 4.0, bsz + 4.0, 9.0);
                            markhor_render::fill_rounded(ctx, bx - 2.0, by - 2.0, bsz + 4.0, bsz + 4.0, 9.0, t.colors.c(&t.colors.surface).with_alpha(0.94));
                            markhor_render::stroke_rounded(ctx, bx - 2.0, by - 2.0, bsz + 4.0, bsz + 4.0, 9.0, t.colors.c(&t.colors.border).with_alpha(0.55), 1.0);
                            icons.draw_icon_app(ctx, icon_key, title, "", bx, by, bsz);
                        }
                        None => {
                            // No snapshot for this window
                            // (compositor off or minimised): honest
                            // icon tile, as before.
                            markhor_render::fill_rounded(ctx, 0.0, 0.0, tile_w as f64, tile_h as f64, m.radius_lg, t.colors.c(&t.colors.surface).with_alpha(0.9));
                            let isz = (tile_h as f64 * 0.3).clamp(24.0, 48.0); icons.draw_icon_app(ctx, icon_key, title, "", (tile_w as f64 - isz) / 2.0, (tile_h as f64 - isz) / 2.0, isz);
                        }
                    }
                    gray(ctx);
                    markhor_render::draw_text_box(ctx, 0.0, (tile_h + 6) as f64, tile_w as f64, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), title, true);
                }
                _ if (300..400).contains(&id) => {
                    // Space-remove badge, node-local (centre 9,9).
                    markhor_render::set(ctx, Rgba(0.1, 0.1, 0.12, 0.9));
                    ctx.arc(9.0, 9.0, 9.0, 0.0, std::f64::consts::TAU);
                    let _ = ctx.fill();
                    markhor_render::set(ctx, Rgba(1.0, 1.0, 1.0, 1.0));
                    ctx.set_line_width(1.6);
                    ctx.move_to(5.0, 5.0);
                    ctx.line_to(13.0, 13.0);
                    ctx.move_to(13.0, 5.0);
                    ctx.line_to(5.0, 13.0);
                    let _ = ctx.stroke();
                }
                _ => {
                    let Some(&i) = pill_by_id.get(&id) else { return };
                    let d = pills[i].4;
                    let active = d == current_desktop;
                    let drag_target = mc_drag.is_some() && mc_hover_pill == Some(d);
                    let thumb_h = (pill_h - 22).max(1) as f64;
                    // Miniature desktop: blurred snapshot for
                    // the current Place, surface tint for the
                    // rest, window rects at true relative
                    // geometry in both.
                    ctx.save().unwrap();
                    markhor_render::rounded_rect(ctx, 0.0, 0.0, pill_w as f64, thumb_h, m.radius_md);
                    ctx.clip();
                    if active {
                        if let Some(bg) = &mc_bg {
                            ctx.save().unwrap();
                            ctx.scale(pill_w as f64 / bg.width().max(1) as f64,
                                      thumb_h / bg.height().max(1) as f64);
                            let pat = cairo::SurfacePattern::create(bg);
                            pat.set_filter(cairo::Filter::Bilinear);
                            let _ = ctx.set_source(&pat);
                            let _ = ctx.paint();
                            ctx.restore().unwrap();
                        } else {
                            markhor_render::fill_rounded(ctx, 0.0, 0.0, pill_w as f64, thumb_h,
                                m.radius_md, t.colors.c(&t.colors.surface).with_alpha(0.85));
                        }
                    } else {
                        markhor_render::fill_rounded(ctx, 0.0, 0.0, pill_w as f64, thumb_h,
                            m.radius_md, t.colors.c(&t.colors.surface).with_alpha(0.55));
                    }
                    for (wd, wx, wy, ww, wh) in &space_wins {
                        if *wd != d { continue; }
                        let rx = *wx as f64 / sw.max(1) as f64 * pill_w as f64;
                        let ry = *wy as f64 / sh.max(1) as f64 * thumb_h;
                        let rw = (*ww as f64 / sw.max(1) as f64 * pill_w as f64).max(6.0);
                        let rh = (*wh as f64 / sh.max(1) as f64 * thumb_h).max(5.0);
                        markhor_render::fill_rounded(ctx, rx, ry, rw, rh, 2.0,
                            t.colors.c(&t.colors.text).with_alpha(0.22));
                        markhor_render::stroke_rounded(ctx, rx, ry, rw, rh, 2.0,
                            t.colors.c(&t.colors.border).with_alpha(0.8), 0.75);
                    }
                    ctx.restore().unwrap();
                    let ring = if drag_target || active {
                        t.colors.c(&t.colors.accent)
                    } else if mc_hover_pill == Some(d) {
                        t.colors.c(&t.colors.text).with_alpha(0.55)
                    } else {
                        t.colors.c(&t.colors.border).with_alpha(0.6)
                    };
                    markhor_render::stroke_rounded(ctx, 1.0, 1.0, pill_w as f64 - 2.0, thumb_h - 2.0,
                        m.radius_md, ring, if drag_target || active { 2.5 } else { 1.0 });
                    gray(ctx);
                    markhor_render::draw_text_box_vcenter(ctx, 0.0, thumb_h, pill_w as f64, 22.0,
                        &m.font_family, m.small_font_size + 1.0,
                        if active { markhor_render::Weight::Semibold } else { markhor_render::Weight::Normal },
                        t.colors.c(&t.colors.text), &place_name(d), true);
                }
            }
        };
        // Take the scene out so the painter can borrow the icon
        // cache (disjoint fields, but the scene lives inside
        // self.mc).
        let mut scene = match &mut self.mc {
            Some(mc) => std::mem::replace(&mut mc.scene, markhor_render::scene::Scene::new()),
            None => return,
        };
        if mc_alpha < 0.999 || prev_alpha < 0.999 {
            scene.frame_present_changed(&self.conn, mc_win, sw as i32, sh as i32, &specs, painter, m.repaint_block_px);
        } else {
            scene.frame(&self.conn, mc_win, sw as i32, sh as i32, &specs, painter);
        }
        if let Some(mc) = &mut self.mc {
            mc.scene = scene;
            mc.prev_alpha = mc_alpha;
            mc.tiles = tiles;
            mc.pills = pills;
            mc.add_pill = add_pill;
        }
        // The MC window's backing pixmap is replaced by the server
        // during the map/draw burst (the same effect that blanked frame
        // titlebars): drop the compositor's cached picture for it so the
        // next paint re-names the final pixmap, and force that paint.
        if let Some(c) = &mut self.comp {
            c.invalidate(&self.conn, mc_win);
            c.dirty = true;
        }
        let _ = self.conn.flush();
    }

    /// Item N8: (re)build the server keymap snapshot used to
    /// resolve binding keysyms to keycodes.
    /// R265: tile `w` to `side` (shared by IPC tile and
    /// drag-to-edge release). Caller handles untile/fullscreen.
    fn apply_tile(&mut self, w: Window, side: &str) {
        let (ax, ay, aw, ah) = self.workarea();
        if let Some(mut c) = self.clients.get(&w).cloned() {
            if c.tiled.is_none() && !c.maximised {
                c.restore.enter_normal_state((c.x, c.y, c.w, c.h));
            }
            c.tiled = Some(side.to_string());
            let ext = if c.csd { c.gtk_extents } else { (0, 0, 0, 0) };
            let (tx, ty, tw, th) = wmcore::tile_rect(
                (ax, ay, aw, ah), self.tb_for(&c), side,
                c.min_w, c.min_h, c.max_w, c.max_h, ext);
            (c.x, c.y, c.w, c.h) = (tx, ty, tw, th);
            c.maximised = false;
            self.clients.insert(w, c);
            self.layout(w);
        }
    }

    /// R265: show/move/hide the tiling preview overlay
    /// for the current drag zone (None hides it).
    fn update_tile_preview(&mut self, zone: Option<&'static str>, client: Window) {
        if zone.is_none() {
            if let Some((win, _)) = self.tile_preview.take() {
                let _ = self.conn.destroy_window(win);
                let _ = self.conn.flush();
            }
            return;
        }
        let zone = zone.unwrap();
        if self.tile_preview.map(|(_, z)| z) == Some(zone) {
            return;
        }
        if let Some((win, _)) = self.tile_preview.take() {
            let _ = self.conn.destroy_window(win);
        }
        let work = self.workarea();
        let target = if zone == "maximise" {
            work
        } else {
            match self.clients.get(&client).cloned() {
                Some(c) => {
                    let ext = if c.csd { c.gtk_extents } else { (0, 0, 0, 0) };
                    let (tx, ty, tw, th) = wmcore::tile_rect(
                        work, self.tb_for(&c), zone,
                        c.min_w, c.min_h, c.max_w, c.max_h, ext);
                    (tx, ty - self.tb_for(&c), tw, th + self.tb_for(&c) as u32)
                }
                None => return,
            }
        };
        let (x, y, w, h) = wmcore::tile_preview_rect(target, self.theme.metrics.spacing_sm);
        let Ok(win) = markhor_x11::create_argb_window_bg(
            &self.conn, self.screen, self.root, x as i16, y as i16, w as u16, h as u16,
            self.visual, self.colormap, EventMask::EXPOSURE, true,
            0xff00_0000 | self.theme.theme.colors.surface_pixel(),
        ) else { return };
        if self.comp.is_none() {
            markhor_render::shape_window_rounded(&self.conn, win, 0, 0, w as i32, h as i32,
                self.theme.metrics.window_radius);
        }
        // Empty input shape: preview never intercepts.
        {
            use x11rb::protocol::shape::{self, SK, SO};
            let none: [Rectangle; 0] = [];
            let _ = shape::rectangles(&self.conn, SO::SET, SK::INPUT, ClipOrdering::UNSORTED, win, 0, 0, &none);
        }
        let _ = self.conn.map_window(win);
        let _ = self.conn.configure_window(win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
        self.tile_preview = Some((win, zone));
        // Paint: accent wash + ring (same pair as the
        // switcher selection / drop ring).
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let mut surf = markhor_render::new_surface(w as i32, h as i32);
        {
            let ctx = cairo::Context::new(&surf).unwrap();
            markhor_render::fill_rounded(&ctx, 0.0, 0.0, w as f64, h as f64,
                m.window_radius, t.colors.c(&t.colors.accent).with_alpha(0.22));
            markhor_render::stroke_rounded(&ctx, 0.0, 0.0, w as f64, h as f64,
                m.window_radius, t.colors.c(&t.colors.accent), 2.0);
        }
        markhor_render::present(&self.conn, win, &mut surf, 0, 0);
        if let Some(c) = &mut self.comp { c.note_window(win); c.dirty = true; }
        let _ = self.conn.flush();
        println!("WM_TILE_PREVIEW zone={} rect={},{},{}x{}", zone, x, y, w, h);
    }

    // --- Alt/Super+Tab switcher (2026-12-19) -------------------
    fn open_switcher(&mut self, forward: bool, modifier: u16) {
        if self.switcher.is_some() {
            self.step_switcher(forward);
            return;
        }
        // MRU: stacking is bottom..top and focus() pushes to
        // the top, so reversed stacking is most-recent-first.
        let wins: Vec<Window> = self.stacking.iter().rev().copied()
            .filter(|w| self.clients.get(w)
                .map(|c| !c.background
                    // R7: a modal dialog is represented by its
                    // parent entry (focus redirects to it).
                    && !(c.modal && c.transient_for.is_some()))
                .unwrap_or(false)).collect();
        if wins.is_empty() {
            return;
        }
        let sel = if wins.len() > 1 {
            if forward { 1 } else { wins.len() - 1 }
        } else { 0 };
        let mon = markhor_x11::primary_monitor(&self.conn, self.screen);
        // R11: grid fits the monitor at any window count.
        let (cols, cell, cell_h) = wmcore::switcher_grid(wins.len(), mon.w, mon.h);
        let rows = (wins.len() as i32 + cols - 1) / cols;
        let (x, y, w, h) = markhor_x11::centered_rect(mon, cols * cell + 24, rows * cell_h + 44);
        let Ok(win) = markhor_x11::create_argb_window_bg(
            &self.conn, self.screen, self.root, x as i16, y as i16, w as u16, h as u16,
            self.visual, self.colormap,
            EventMask::KEY_PRESS | EventMask::KEY_RELEASE | EventMask::EXPOSURE
                | EventMask::BUTTON_PRESS,
            true, 0xff00_0000 | self.theme.theme.colors.surface_pixel(),
        ) else { return };
        // Rounded card on both paths: shape comp-off, alpha comp-on.
        // Shape at the CARD radius (window_radius + 6, what
        // draw_switcher fills): shape_frame_rect's plain
        // window_radius left transparent corner crescents
        // inside the shape, which a bare server shows black
        // (2026-12-21 grey-slab audit).
        if self.comp.is_none() {
            markhor_render::shape_window_rounded(&self.conn, win, 0, 0, w, h,
                markhor_appkit::card_radius(&self.theme.metrics));
        }
        let _ = self.conn.map_window(win);
        let _ = self.conn.configure_window(win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
        // Grab the keyboard so Tab/Esc and the modifier RELEASE
        // reach the WM wherever focus was.
        let _ = self.conn.grab_keyboard(false, win, Time::CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC);
        self.switcher = Some(Switcher { win, wins, sel, modifier, rect: (x, y, w, h), cell: (cell, cell_h) });
        println!("SWITCHER_OPEN windows={} sel={}", self.switcher.as_ref().unwrap().wins.len(), sel);
        self.draw_switcher();
        if let Some(c) = &mut self.comp { c.note_window(win); c.dirty = true; }
        let _ = self.conn.flush();
    }

    fn step_switcher(&mut self, forward: bool) {
        // R7: windows closed while the switcher is open are
        // pruned, so selection never lands on a dead tile.
        let alive: Vec<Window> = self.switcher.as_ref()
            .map(|sw| sw.wins.iter().copied()
                .filter(|w| self.clients.contains_key(w)).collect())
            .unwrap_or_default();
        if let Some(sw) = &mut self.switcher {
            if alive.is_empty() {
                // handled below by close path
            } else if alive.len() != sw.wins.len() {
                sw.sel = sw.sel.min(alive.len() - 1);
                sw.wins = alive;
            }
        }
        if self.switcher.as_ref().map(|sw| sw.wins.is_empty()).unwrap_or(false) {
            self.close_switcher(false);
            return;
        }
        if let Some(sw) = &mut self.switcher {
            sw.sel = wmcore::switch_step(sw.sel, sw.wins.len(), forward);
            println!("SWITCHER_STEP sel={}", sw.sel);
        }
        self.draw_switcher();
    }

    /// R270: volume/brightness OSD card (media keys had
    /// zero visual feedback). Auto-hides in the idle tick.
    fn show_osd(&mut self, label: &str, pct: i32) {
        if let Some((win, _)) = self.osd.take() {
            let _ = self.conn.destroy_window(win);
        }
        let (x, y, w, h) = wmcore::osd_rect(self.workarea());
        let Ok(win) = markhor_x11::create_argb_window_bg(
            &self.conn, self.screen, self.root, x as i16, y as i16, w as u16, h as u16,
            self.visual, self.colormap, EventMask::EXPOSURE, true,
            0xff00_0000 | self.theme.theme.colors.surface_pixel(),
        ) else { return };
        if self.comp.is_none() {
            markhor_render::shape_window_rounded(&self.conn, win, 0, 0, w as i32, h as i32,
                markhor_appkit::card_radius(&self.theme.metrics));
        }
        {
            use x11rb::protocol::shape::{self, SK, SO};
            let none: [Rectangle; 0] = [];
            let _ = shape::rectangles(&self.conn, SO::SET, SK::INPUT, ClipOrdering::UNSORTED, win, 0, 0, &none);
        }
        let _ = self.conn.map_window(win);
        let _ = self.conn.configure_window(win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let mut surf = markhor_render::new_surface(w as i32, h as i32);
        {
            let ctx = cairo::Context::new(&surf).unwrap();
            let base = t.colors.c(&t.colors.surface);
            markhor_render::fill_rounded(&ctx, 0.0, 0.0, w as f64, h as f64,
                markhor_appkit::card_radius(&m), base.with_alpha(markhor_appkit::popup_surface_alpha(self.comp.is_some())));
            markhor_render::stroke_rounded(&ctx, 0.0, 0.0, w as f64, h as f64,
                markhor_appkit::card_radius(&m), t.colors.c(&t.colors.border).with_alpha(markhor_appkit::POPUP_BORDER_ALPHA), 1.0);
            // Speaker with waves by level (item 11):
            // volume OSDs draw 0-3 arcs, mute a cross;
            // brightness keeps the plain label.
            if label == "Volume" || label == "Muted" {
                let waves = markhor_core::volume_waves(
                    Some(pct), label == "Muted");
                let ink = t.colors.c(&t.colors.text);
                let (sx, sy) = (w as f64 / 2.0 - 34.0, 10.0);
                markhor_render::set(&ctx, ink);
                ctx.move_to(sx, sy + 5.0);
                ctx.line_to(sx + 4.0, sy + 5.0);
                ctx.line_to(sx + 10.0, sy);
                ctx.line_to(sx + 10.0, sy + 16.0);
                ctx.line_to(sx + 4.0, sy + 11.0);
                ctx.line_to(sx, sy + 11.0);
                ctx.close_path();
                let _ = ctx.fill();
                ctx.set_line_width(1.8);
                ctx.set_line_cap(cairo::LineCap::Round);
                if waves == 0 {
                    ctx.move_to(sx + 14.0, sy + 4.0);
                    ctx.line_to(sx + 22.0, sy + 12.0);
                    ctx.move_to(sx + 22.0, sy + 4.0);
                    ctx.line_to(sx + 14.0, sy + 12.0);
                    let _ = ctx.stroke();
                } else {
                    for i in 0..waves {
                        let r = 4.0 + i as f64 * 4.0;
                        ctx.arc(sx + 11.0, sy + 8.0, r,
                            -0.9, 0.9);
                        let _ = ctx.stroke();
                    }
                }
                markhor_render::draw_text_box_vcenter(&ctx,
                    w as f64 / 2.0 - 4.0, 8.0, 64.0, 20.0,
                    &m.font_family, m.font_size,
                    markhor_render::Weight::Semibold, ink,
                    if waves == 0 { "Muted" } else { label }, false);
            } else {
                markhor_render::draw_text_box_vcenter(&ctx, 0.0, 8.0, w as f64, 20.0,
                    &m.font_family, m.font_size, markhor_render::Weight::Semibold,
                    t.colors.c(&t.colors.text), label, true);
            }
            // Segmented bar (16 segments, macOS style).
            let filled = wmcore::osd_segments(pct);
            let seg_w = (w as f64 - 32.0 - 15.0 * 3.0) / 16.0;
            for i in 0..16 {
                let sx = 16.0 + i as f64 * (seg_w + 3.0);
                let col = if i < filled {
                    t.colors.c(&t.colors.text)
                } else {
                    t.colors.c(&t.colors.text).with_alpha(0.18)
                };
                markhor_render::fill_rounded(&ctx, sx, 38.0, seg_w, 8.0, 2.0, col);
            }
        }
        markhor_render::present(&self.conn, win, &mut surf, 0, 0);
        if let Some(c) = &mut self.comp { c.note_window(win); c.dirty = true; }
        let _ = self.conn.flush();
        self.osd = Some((win, std::time::Instant::now()));
        println!("WM_OSD label={} pct={}", label, pct);
    }

    fn hide_osd(&mut self) {
        if let Some((win, _)) = self.osd.take() {
            let _ = self.conn.destroy_window(win);
            let _ = self.conn.flush();
        }
    }

    /// R266: Up/Down/Home/End grid navigation.
    fn step_switcher_grid(&mut self, delta_rows: i32) {
        if let Some(sw) = &mut self.switcher {
            let cols = ((sw.rect.2 - 24) / sw.cell.0.max(1)).max(1);
            sw.sel = wmcore::switch_step_grid(sw.sel, sw.wins.len(), cols, delta_rows);
        }
        self.draw_switcher();
    }

    fn jump_switcher(&mut self, last: bool) {
        if let Some(sw) = &mut self.switcher {
            sw.sel = if last { sw.wins.len().saturating_sub(1) } else { 0 };
        }
        self.draw_switcher();
    }

    fn close_switcher(&mut self, commit: bool) {
        let Some(sw) = self.switcher.take() else { return };
        let _ = self.conn.ungrab_keyboard(Time::CURRENT_TIME);
        let _ = self.conn.destroy_window(sw.win);
        if let Some(c) = &mut self.comp {
            c.note_rect(sw.rect.0, sw.rect.1, sw.rect.2, sw.rect.3);
            c.dirty = true;
        }
        println!("SWITCHER_CLOSE commit={} sel={}", commit, sw.sel);
        if commit {
            if let Some(&target) = sw.wins.get(sw.sel) {
                if let Some(c) = self.clients.get(&target).cloned() {
                    if c.desktop != self.current_desktop {
                        self.switch_desktop(c.desktop);
                    }
                    self.focus(target); // un-minimises too
                }
            }
        }
        let _ = self.conn.flush();
    }

    fn draw_switcher(&mut self) {
        let Some(sw) = &self.switcher else { return };
        let (win, wins, sel, (_, _, w, h)) = (sw.win, sw.wins.clone(), sw.sel, sw.rect);
        let (cell_w, cell_h) = sw.cell;
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let mut surf = markhor_render::new_surface(w, h);
        {
            let ctx = cairo::Context::new(&surf).unwrap();
            let base = t.colors.c(&t.colors.surface);
            markhor_render::fill_rounded(&ctx, 0.0, 0.0, w as f64, h as f64,
                markhor_appkit::card_radius(&m), base.with_alpha(markhor_appkit::popup_surface_alpha(self.comp.is_some())));
            markhor_render::stroke_rounded(&ctx, 0.0, 0.0, w as f64, h as f64,
                markhor_appkit::card_radius(&m), t.colors.c(&t.colors.border).with_alpha(markhor_appkit::POPUP_BORDER_ALPHA), 1.0);
            let cell = cell_w;
            let cols = ((w - 24) / cell).max(1);
            // Icon/label metrics scale with the shrunk cell.
            let icon = (cell as f64 * 0.5).clamp(28.0, 56.0);
            let label_y = cell_h as f64 - 38.0;
            // Round-2 audit: cells were labelled by window
            // TITLE (folder/document names), so the switcher
            // named documents, not apps, and identical titles
            // were indistinguishable. Label by app, with the
            // title/number only to disambiguate repeats.
            let label_src: Vec<(&str, &str, &str)> = wins.iter()
                .map(|target| match self.clients.get(target) {
                    Some(c) => (c.class.as_str(), c.instance.as_str(),
                                c.title.as_str()),
                    None => ("", "", ""),
                }).collect();
            let labels = markhor_core::names::switcher_labels(&label_src);
            for (i, target) in wins.iter().enumerate() {
                let Some(c) = self.clients.get(target).cloned() else { continue };
                let (cx, cy) = (12 + (i as i32 % cols) * cell, 12 + (i as i32 / cols) * cell_h);
                if i == sel {
                    markhor_render::fill_rounded(&ctx, cx as f64 + 2.0, cy as f64, (cell - 4) as f64, (cell_h - 4) as f64,
                        m.window_radius, t.colors.c(&t.colors.accent).with_alpha(0.22));
                    markhor_render::stroke_rounded(&ctx, cx as f64 + 2.0, cy as f64, (cell - 4) as f64, (cell_h - 4) as f64,
                        m.window_radius, t.colors.c(&t.colors.accent), 2.0);
                }
                self.icons.draw_icon_app(&ctx, &c.class, &c.title, "",
                    cx as f64 + (cell as f64 - icon) / 2.0, cy as f64 + 6.0, icon);
                // Two lines when disambiguated ("Minder" /
                // "Downloads"): one line truncated both
                // Minder cells to the same "Minder — Do…".
                let label = labels.get(i).map(|l| l.as_str())
                    .unwrap_or(&c.title);
                match label.split_once(" \u{2014} ") {
                    Some((app, doc)) => {
                        markhor_render::draw_text_box_vcenter(&ctx, cx as f64 + 4.0, cy as f64 + label_y,
                            (cell - 8) as f64, 16.0, &m.font_family, m.small_font_size,
                            markhor_render::Weight::Semibold, t.colors.c(&t.colors.text),
                            app, true);
                        markhor_render::draw_text_box_vcenter(&ctx, cx as f64 + 4.0, cy as f64 + label_y + 16.0,
                            (cell - 8) as f64, 16.0, &m.font_family, m.small_font_size,
                            markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary),
                            doc, true);
                    }
                    None => {
                        markhor_render::draw_text_box_vcenter(&ctx, cx as f64 + 4.0, cy as f64 + label_y + 2.0,
                            (cell - 8) as f64, 28.0, &m.font_family, m.small_font_size,
                            markhor_render::Weight::Normal, t.colors.c(&t.colors.text),
                            label, true);
                    }
                }
            }
            if let Some(c) = wins.get(sel).and_then(|t2| self.clients.get(t2)) {
                markhor_render::draw_text_box_vcenter(&ctx, 12.0, h as f64 - 34.0, (w - 24) as f64, 24.0,
                    &m.font_family, m.font_size, markhor_render::Weight::Semibold,
                    t.colors.c(&t.colors.text),
                    labels.get(sel).map(|l| l.as_str()).unwrap_or(&c.title), true);
            }
        }
        markhor_render::present(&self.conn, win, &mut surf, 0, 0);
        if let Some(c) = &mut self.comp { c.note_window(win); c.dirty = true; }
        let _ = self.conn.flush();
    }

    fn load_keymap(&mut self) {
        let setup = self.conn.setup().clone();
        let (first, last) = (setup.min_keycode, setup.max_keycode);
        self.kb_keymap.clear();
        if let Ok(cookie) = self.conn.get_keyboard_mapping(first, last - first + 1) {
            if let Ok(rep) = cookie.reply() {
                let per = rep.keysyms_per_keycode as usize;
                if per > 0 {
                    for (i, chunk) in rep.keysyms.chunks(per).enumerate() {
                        let syms: Vec<u32> = chunk.iter().map(|k| *k as u32).collect();
                        self.kb_keymap.insert(first + i as u8, syms);
                    }
                }
            }
        }
    }

    fn keycode_for(&self, keysym: u32) -> Option<u8> {
        // Prefer a key whose UNSHIFTED keysym matches (so
        // "ctrl+3" grabs the digit key, not a shifted symbol).
        for (code, syms) in &self.kb_keymap {
            if syms.first() == Some(&keysym) {
                return Some(*code);
            }
        }
        for (code, syms) in &self.kb_keymap {
            if syms.contains(&keysym) {
                return Some(*code);
            }
        }
        None
    }

    /// Item N8: drop all shortcut grabs and re-grab from
    /// keybindings.toml (defaults + user overrides). Called at
    /// startup and whenever the file's mtime changes, so a
    /// Settings rebind takes effect without a session restart.
    /// Real Alt/Super/NumLock masks from the server modifier
    /// map (2026-12-19). Bindings are written canonically
    /// (Alt=Mod1, Super=Mod4, NumLock=Mod2) but a guest
    /// keymap need not agree — hard-coded masks are how every
    /// shortcut silently dies in a VM.
    fn load_modifiers(&mut self) {
        if self.kb_keymap.is_empty() { self.load_keymap(); }
        let Ok(rep) = self.conn.get_modifier_mapping().ok().and_then(|c| c.reply().ok()).ok_or(()) else { return };
        let per = rep.keycodes_per_modifier() as usize;
        if per == 0 { return; }
        let masks = [1u16, 2, 4, 8, 16, 32, 64, 128];
        let find = |syms_wanted: &[u32], dflt: u16| -> u16 {
            for (row, codes) in rep.keycodes.chunks(per).enumerate() {
                if codes.iter().filter(|c| **c != 0).any(|c|
                    self.kb_keymap.get(c).map(|syms| syms.iter().any(|s| syms_wanted.contains(s))).unwrap_or(false)) {
                    return masks[row.min(7)];
                }
            }
            dflt
        };
        self.mod_masks = (
            find(&[0xffe9, 0xffea, 0xffe7, 0xffe8], 8),   // Alt/Meta
            find(&[0xffeb, 0xffec], 64),                    // Super
            find(&[0xff7f], 16),                            // Num_Lock
        );
        println!("MOD_MASKS alt={} super={} numlock={}", self.mod_masks.0, self.mod_masks.1, self.mod_masks.2);
    }
    fn mods_to_real(&self, m: u16) -> u16 {
        use markhor_core::keybinds::*;
        (m & (MOD_SHIFT | MOD_CTRL))
            | if m & MOD_ALT != 0 { self.mod_masks.0 } else { 0 }
            | if m & MOD_SUPER != 0 { self.mod_masks.1 } else { 0 }
    }
    fn mods_to_canonical(&self, state: u16) -> u16 {
        use markhor_core::keybinds::*;
        (state & (MOD_SHIFT | MOD_CTRL))
            | if state & self.mod_masks.0 != 0 { MOD_ALT } else { 0 }
            | if state & self.mod_masks.1 != 0 { MOD_SUPER } else { 0 }
    }

    fn grab_bindings(&mut self) {
        for (code, mods) in std::mem::take(&mut self.kb_grabbed) {
            let _ = self.conn.ungrab_key(code, self.root, mods.into());
        }
        self.kb_grabs.clear();
        if self.kb_keymap.is_empty() {
            self.load_keymap();
        }
        self.load_modifiers();
        // load_all preserves duplicate actions (second
        // chords, same command on two chords) in file
        // order; the old map load collapsed them.
        let mut bindings: Vec<(String, String)> = markhor_core::keybinds::load_all();
        // Super+Tab always switches too (macOS Cmd+Tab muscle
        // memory), unless the user bound that chord elsewhere.
        // Compare parsed chords, not text: "Super+Tab" in
        // the file is the same chord.
        for (a, b) in [("switch-window", "super+tab"), ("switch-window-back", "super+shift+tab")] {
            let want = markhor_core::keybinds::parse_binding(b);
            if !bindings.iter().any(|(_, t)| markhor_core::keybinds::parse_binding(t) == want) {
                bindings.push((a.to_string(), b.to_string()));
            }
        }
        let lock_variants: [u16; 4] = [
            0,
            self.mod_masks.2,
            u16::from(ModMask::LOCK),
            self.mod_masks.2 | u16::from(ModMask::LOCK),
        ];
        // S15-021: conflicts are reported, never silent. First
        // binding in load_all order (builtins, then custom
        // file order) keeps the chord.
        {
            let mut seen: std::collections::HashMap<(u16, u32), String> = std::collections::HashMap::new();
            bindings.retain(|(action, text)| {
                let Some(k) = markhor_core::keybinds::parse_binding(text) else { return true };
                match seen.get(&k) {
                    Some(other) => {
                        let msg = format!("KEYBIND_CONFLICT {} and {} both bound to {}; {} keeps it -- rebind in Settings > Keyboard > Shortcuts", other, action, text, other);
                        println!("{}", msg); markhor_core::log("markhor-wm", &msg);
                        let _ = std::process::Command::new("notify-send").args(["Shortcut conflict", &msg]).spawn();
                        false
                    }
                    None => { seen.insert(k, action.clone()); true }
                }
            });
        }
        for (action, text) in &bindings {
            let Some((mods, keysym)) = markhor_core::keybinds::parse_binding(text) else {
                markhor_core::log("markhor-wm", &format!("KEYBIND_BAD action={} binding={:?}", action, text));
                continue;
            };
            let Some(code) = self.keycode_for(keysym) else {
                markhor_core::log("markhor-wm", &format!("KEYBIND_NOKEY action={} binding={:?}", action, text));
                continue;
            };
            for extra in lock_variants {
                let m = self.mods_to_real(mods) | extra;
                let _ = self.conn.grab_key(true, self.root, m.into(), code, GrabMode::ASYNC, GrabMode::ASYNC);
                self.kb_grabbed.push((code, m));
            }
            self.kb_grabs.push((action.clone(), mods, keysym, code));
        }
        // S15-022: XF86 media/brightness keys, no modifiers.
        for (action, keysym) in [("media-volume-up", 0x1008ff13u32), ("media-volume-down", 0x1008ff11),
            ("media-mute", 0x1008ff12), ("media-brightness-up", 0x1008ff02),
            ("media-brightness-down", 0x1008ff03), ("media-play", 0x1008ff14),
            ("media-next", 0x1008ff17), ("media-prev", 0x1008ff16), ("media-stop", 0x1008ff15)] {
            if let Some(code) = self.keycode_for(keysym) {
                for extra in lock_variants {
                    let _ = self.conn.grab_key(true, self.root, extra.into(), code, GrabMode::ASYNC, GrabMode::ASYNC);
                    self.kb_grabbed.push((code, extra));
                }
                self.kb_grabs.push((action.to_string(), 0, keysym, code));
            }
        }
        self.kb_mtime = markhor_core::keybinds::mtime();
        println!("KEYBINDS_LOADED count={}", self.kb_grabs.len());
        markhor_core::log("markhor-wm", &format!("KEYBINDS_LOADED count={}", self.kb_grabs.len()));
        let _ = self.conn.flush();
    }

    /// Item N8: fire one bound action.
    fn run_key_action(&mut self, action: &str, mods: u16) {
        println!("KEYBIND_FIRED action={}", action);
        markhor_core::log("markhor-wm", &format!("KEYBIND_FIRED action={}", action));
        match action {
            "launchpad" => {
                let _ = markhor_ipc::call("launcher", &serde_json::json!({"cmd": "launchpad"}));
            }
            "spotlight" => {
                let _ = markhor_ipc::call("launcher", &serde_json::json!({"cmd": "spotlight"}));
            }
            "mission-control" => self.toggle_mission_control(),
            "lock" => {
                markhor_core::apps::launch(&["markhor-lock".to_string()]);
            }
            "screenshot-full" => {
                markhor_core::apps::launch(&["markhor-screenshot".to_string(), "--full".to_string()]);
            }
            "screenshot-region" => {
                markhor_core::apps::launch(&["markhor-screenshot".to_string(), "--region".to_string()]);
            }
            "terminal" => {
                let apps = markhor_core::apps::scan();
                let entry = apps
                    .iter()
                    .find(|a| a.id == "markhor-terminal" || a.id == "xfce4-terminal")
                    .cloned();
                match entry {
                    Some(e) => {
                        let _ = markhor_core::apps::launch_entry(&e, &[], &[], "markhor-wm");
                    }
                    None => {
                        markhor_core::apps::launch(&["xfce4-terminal".to_string()]);
                    }
                }
            }
            "files" => {
                markhor_core::apps::launch(&["markhor-files".to_string()]);
            }
            "tile-left" => {
                self.ipc(&serde_json::json!({"cmd": "tile", "side": "left"}));
            }
            "tile-right" => {
                self.ipc(&serde_json::json!({"cmd": "tile", "side": "right"}));
            }
            "tile-top" => {
                self.ipc(&serde_json::json!({"cmd": "tile", "side": "top"}));
            }
            "tile-bottom" => {
                self.ipc(&serde_json::json!({"cmd": "tile", "side": "bottom"}));
            }
            "minimise" => {
                self.ipc(&serde_json::json!({"cmd": "minimise"}));
            }
            "focus-dock" => {
                if markhor_ipc::call("dock", &serde_json::json!({"cmd": "focus"})).is_err() {
                    markhor_core::log("markhor-wm", "FOCUS_DOCK no dock IPC (dock not running?)");
                }
            }
            "focus-menubar" => {
                if markhor_ipc::call("panel", &serde_json::json!({"cmd": "focus-menubar"})).is_err() {
                    markhor_core::log("markhor-wm", "FOCUS_MENUBAR no panel IPC (panel not running?)");
                }
            }
            "maximise" => {
                self.ipc(&serde_json::json!({"cmd": "zoom"}));
            }
            "switch-window" | "switch-window-back" => {
                // R31: a Ctrl-bound (or F-key-bound) switcher
                // recorded Alt as its commit modifier, so
                // releasing Ctrl never committed and the
                // switcher hung until Esc/Return. Record the
                // real chord modifier; 0 = none (F-key: commit
                // on Return/click, Esc cancels).
                use markhor_core::keybinds::*;
                let modifier = [MOD_SUPER, MOD_ALT, MOD_CTRL]
                    .into_iter().find(|m| mods & m != 0).unwrap_or(0);
                self.open_switcher(action == "switch-window", modifier);
            }
            "close-window" => {
                self.ipc(&serde_json::json!({"cmd": "close"}));
            }
            a if a.starts_with("media-") => {
                use markhor_core::hw;
                let note = match a {
                    "media-volume-up" => hw::sound_volume().map(|v| format!("{:?}", hw::sound_set_volume((v + 5).min(100)))),
                    "media-volume-down" => hw::sound_volume().map(|v| format!("{:?}", hw::sound_set_volume((v - 5).max(0)))),
                    "media-mute" => Some(format!("{:?}", hw::sound_set_mute(!hw::sound_muted()))),
                    "media-brightness-up" => hw::brightness_pct().map(|v| format!("{:?}", hw::brightness_set((v + 5).min(100)))),
                    "media-brightness-down" => hw::brightness_pct().map(|v| format!("{:?}", hw::brightness_set((v - 5).max(0)))),
                    "media-play" => Some(format!("playerctl={:?}", std::process::Command::new("playerctl").arg("play-pause").spawn().map(|_| ()))),
                    "media-next" => Some(format!("playerctl={:?}", std::process::Command::new("playerctl").arg("next").spawn().map(|_| ()))),
                    "media-prev" => Some(format!("playerctl={:?}", std::process::Command::new("playerctl").arg("previous").spawn().map(|_| ()))),
                    _ => Some(format!("playerctl={:?}", std::process::Command::new("playerctl").arg("stop").spawn().map(|_| ()))),
                };
                markhor_core::log("markhor-wm", &format!("MEDIA_KEY {} -> {}", a, note.unwrap_or_else(|| "no device".into())));
                // R270: OSD feedback for volume/brightness.
                match a {
                    "media-volume-up" | "media-volume-down" => {
                        if let Some(v) = hw::sound_volume() {
                            self.show_osd(
                                if v <= 0 || hw::sound_muted() {
                                    "Muted"
                                } else { "Volume" }, v);
                        }
                    }
                    "media-mute" => {
                        let v = hw::sound_volume().unwrap_or(0);
                        self.show_osd(if hw::sound_muted() { "Muted" } else { "Volume" },
                            if hw::sound_muted() { 0 } else { v });
                    }
                    "media-brightness-up" | "media-brightness-down" => {
                        if let Some(v) = hw::brightness_pct() { self.show_osd("Brightness", v); }
                    }
                    _ => {}
                }
            }
            // Owner item 25: free-form command bindings
            // ([[binding]] action="command:..."). Run via
            // sh -c so arguments/pipes work as written;
            // watched spawn surfaces early failure.
            a if a.starts_with("command:") => {
                let cmd = a.trim_start_matches("command:").trim().to_string();
                if !cmd.is_empty() {
                    markhor_core::apps::launch(&["sh".to_string(), "-c".to_string(), cmd]);
                }
            }
            "app-expose" => { self.ipc(&serde_json::json!({"cmd": "app-expose"})); }
            "show-desktop" => { self.ipc(&serde_json::json!({"cmd": "show-desktop"})); }
            "stage-manager" => { self.ipc(&serde_json::json!({"cmd": "stage-manager"})); }
            "space-prev" => { self.ipc(&serde_json::json!({"cmd": "space-prev"})); }
            "space-next" => { self.ipc(&serde_json::json!({"cmd": "space-next"})); }
            "control-center" => {
                // R5: this called "panel" IPC, which nobody
                // served — Super+C was a dead shortcut. The
                // Control Hub serves "control" (hot-corner
                // path already knew); spawn it with "gui"
                // (bare markhor-control is probe mode).
                if markhor_ipc::call("control", &serde_json::json!({"cmd": "toggle"})).is_err() {
                    markhor_core::apps::launch(&["markhor-control".to_string(), "gui".to_string()]);
                }
            }
            _ => {
                if let Some(n) = action.strip_prefix("space-").and_then(|s| s.parse::<u32>().ok()) {
                    if n >= 1 {
                        self.switch_desktop(n - 1);
                    }
                }
            }
        }
    }

    /// Pre-map adoption hold (Player/ffplay): markhor-player
    /// publishes _MARKHOR_ADOPT_WINDOW=[backend_pid,
    /// player_window] on the root the instant it spawns
    /// ffplay, before SDL maps its window. When that window
    /// asks to map, hold it UNMAPPED (no frame, no map) so
    /// it is never visible as a separate window; the player
    /// reparents it into its stage and maps it there. The
    /// hold is bounded: adopt_hold_tick releases the window
    /// to normal framing if the player vanishes or 5 s pass
    /// without adoption, so a dead player can never strand
    /// an invisible playing window. Returns true when held.
    fn adopt_hold(&mut self, win: Window) -> bool {
        if self.adopt_release.remove(&win) {
            return false;
        }
        let atom = self.conn.intern_atom(true, b"_MARKHOR_ADOPT_WINDOW")
            .ok().and_then(|c| c.reply().ok()).map(|r| r.atom).unwrap_or(0);
        if atom == 0 {
            return false;
        }
        let vals = markhor_x11::get_cardinals(&self.conn, self.root, atom);
        let pid = self.client_pid(win);
        if !adopt_match(&vals, pid, win) {
            return false;
        }
        let player = vals[1];
        // The adopter must still exist; a stale property
        // from a dead player must not hide a new window
        // that happens to reuse the pid.
        if markhor_x11::geometry(&self.conn, player).is_none() {
            return false;
        }
        if !self.adopt_held.iter().any(|(w, _, _)| *w == win) {
            self.adopt_held.push((win, player, std::time::Instant::now()));
        }
        println!("WM_ADOPT_HOLD win={:#x} pid={} player={:#x}", win, pid, player);
        markhor_core::log("markhor-wm",
            &format!("WM_ADOPT_HOLD win={:#x} pid={} player={:#x}", win, pid, player));
        true
    }

    /// Release/forget held adoption windows (see adopt_hold).
    /// Adopted (reparented away from root), mapped, or gone
    /// windows are simply forgotten; a window still unmapped
    /// at the root after the deadline — or whose player
    /// died — is framed and mapped normally.
    fn adopt_hold_tick(&mut self) {
        if self.adopt_held.is_empty() {
            return;
        }
        let held = std::mem::take(&mut self.adopt_held);
        for (win, player, since) in held {
            let attrs = self.conn.get_window_attributes(win)
                .ok().and_then(|c| c.reply().ok());
            let Some(attrs) = attrs else { continue }; // gone
            let parent = self.conn.query_tree(win).ok()
                .and_then(|c| c.reply().ok()).map(|r| r.parent).unwrap_or(0);
            if parent != self.root
                || attrs.map_state != MapState::UNMAPPED {
                println!("WM_ADOPT_DONE win={:#x} player={:#x}", win, player);
                continue;
            }
            let player_gone = markhor_x11::geometry(&self.conn, player).is_none();
            if player_gone || since.elapsed() > std::time::Duration::from_secs(5) {
                println!("WM_ADOPT_RELEASE win={:#x} player={:#x} player_gone={} held_ms={}",
                    win, player, player_gone, since.elapsed().as_millis());
                self.adopt_release.insert(win);
                self.frame_client(win);
            } else {
                self.adopt_held.push((win, player, since));
            }
        }
    }

    /// _NET_WM_PID of a client window (0 when unreadable).
    fn client_pid(&self, win: Window) -> u32 {
        let atom = self
            .conn
            .intern_atom(false, b"_NET_WM_PID")
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.atom)
            .unwrap_or(0);
        if atom == 0 {
            return 0;
        }
        markhor_x11::get_cardinals(&self.conn, win, atom).first().copied().unwrap_or(0)
    }

    fn ipc(&mut self, req: &serde_json::Value) -> serde_json::Value {
        let cmd = req.get("cmd").and_then(|c| c.as_str()).unwrap_or("");
        let win = req.get("window").and_then(|w| w.as_u64()).map(|w| w as Window);
        let target = win.or(self.active);
        match cmd {
            "tile" => {
                if let Some(w) = target {
                    let side = req.get("side").and_then(|s| s.as_str()).unwrap_or("left");
                    let (ax, ay, aw, ah) = self.workarea();
                    if let Some(mut c) = self.clients.get(&w).cloned() {
                        // S2-015: same side again / "none" untiles to
                        // the pre-tile rect; tiling never overwrites it.
                        if side == "none" || c.tiled.as_deref() == Some(side) {
                            if let Some((x, y, ww, hh)) = c.restore.exit_normal_state() { (c.x, c.y, c.w, c.h) = (x, y, ww, hh); }
                            c.tiled = None; self.clients.insert(w, c); self.layout(w);
                            return serde_json::json!({"ok": true, "tiled": false});
                        }
                        if c.fullscreen {
                            // Exit fullscreen properly first
                            // (restores pre-fs rect + state),
                            // then tile from there.
                            self.set_fullscreen(w, false);
                            if let Some(nc) = self.clients.get(&w).cloned() { c = nc; }
                        }
                        let _ = (ax, ay, aw, ah, c);
                        self.apply_tile(w, side); // R265 shared
                    }
                    serde_json::json!({"ok": true})
                } else {
                    serde_json::json!({"ok": false, "error": "no window"})
                }
            }
            "minimise" => {
                if let Some(w) = target {
                    self.set_minimised(w, true);
                    serde_json::json!({"ok": true})
                } else {
                    serde_json::json!({"ok": false})
                }
            }
            "reload-wallpaper" => {
                // Item I3: Photos' Set as Wallpaper writes
                // wallpapers.toml then asks for this re-render.
                self.refresh_wallpaper(true);
                if let Some(c) = &mut self.comp {
                    c.request_full();
                }
                serde_json::json!({"ok": true})
            }
            "zoom" => {
                if let Some(w) = target {
                    let on = !self.clients.get(&w).map(|c| c.maximised).unwrap_or(false);
                    self.set_maximised(w, on);
                    serde_json::json!({"ok": true})
                } else {
                    serde_json::json!({"ok": false})
                }
            }
            "fullscreen" => {
                // v0.0.180: explicit fullscreen toggle
                // (same set_fullscreen path as the
                // _NET_WM_STATE client message).
                if let Some(w) = target {
                    let on = !self.clients.get(&w).map(|c| c.fullscreen).unwrap_or(false);
                    self.set_fullscreen(w, on);
                    serde_json::json!({"ok": true, "fullscreen": on})
                } else {
                    serde_json::json!({"ok": false})
                }
            }
            "close" => {
                if let Some(w) = target {
                    self.close_client(w);
                    serde_json::json!({"ok": true})
                } else {
                    serde_json::json!({"ok": false})
                }
            }
            "mission-control" => {
                self.toggle_mission_control();
                serde_json::json!({"ok": true})
            }
            "app-expose" => {
                if let Some(w) = target {
                    self.open_app_expose(w);
                    serde_json::json!({"ok": true})
                } else {
                    serde_json::json!({"ok": false})
                }
            }
            "stage-manager" => {
                let on = req.get("on").and_then(|v| v.as_bool()).unwrap_or(!self.stage_manager);
                self.set_stage_manager(on);
                serde_json::json!({"ok": true, "stage_manager": on})
            }
            "hide-app" => {
                // Item N5: the panel's Hide <App> — minimise
                // every window of the active window's process
                // (falling back to the active window alone when
                // its PID is unreadable).
                if let Some(w) = target {
                    let pid = self.client_pid(w);
                    let wins: Vec<Window> = self
                        .clients
                        .keys()
                        .copied()
                        .filter(|x| pid > 0 && self.client_pid(*x) == pid)
                        .collect();
                    let wins = if wins.is_empty() { vec![w] } else { wins };
                    for x in &wins {
                        self.set_minimised(*x, true);
                    }
                    println!("HIDE_APP pid={} wins={}", pid, wins.len());
                    markhor_core::log("markhor-wm", &format!("HIDE_APP pid={} wins={}", pid, wins.len()));
                    serde_json::json!({"ok": true, "hidden": wins.len()})
                } else {
                    serde_json::json!({"ok": false, "error": "no window"})
                }
            }
            "hide-others" => {
                // R147 macOS app menu: Hide Others —
                // minimise every window not belonging to
                // the active window's process (same
                // desktop only; other Places untouched).
                if let Some(w) = target {
                    let pid = self.client_pid(w);
                    let desk = self.clients.get(&w).map(|c| c.desktop)
                        .unwrap_or(self.current_desktop);
                    let wins: Vec<Window> = self.clients.iter()
                        .filter(|(x, c)| **x != w && c.desktop == desk
                            && !c.minimised
                            && !(pid > 0 && self.client_pid(**x) == pid))
                        .map(|(x, _)| *x).collect();
                    for x in &wins {
                        self.set_minimised(*x, true);
                    }
                    println!("HIDE_OTHERS pid={} wins={}", pid, wins.len());
                    serde_json::json!({"ok": true, "hidden": wins.len()})
                } else {
                    serde_json::json!({"ok": false, "error": "no window"})
                }
            }
            "show-all" => {
                // R147 macOS app menu: Show All — restore
                // every minimised window on this desktop.
                let desk = self.current_desktop;
                let wins: Vec<Window> = self.clients.iter()
                    .filter(|(_, c)| c.desktop == desk && c.minimised)
                    .map(|(x, _)| *x).collect();
                for x in &wins {
                    self.set_minimised(*x, false);
                }
                println!("SHOW_ALL wins={}", wins.len());
                serde_json::json!({"ok": true, "shown": wins.len()})
            }
            "space-move" => {
                if let Some(w) = target {
                    let n = req.get("index").and_then(|i| i.as_u64()).unwrap_or(0) as u32;
                    self.move_to_desktop(w, n);
                    serde_json::json!({"ok": true})
                } else {
                    serde_json::json!({"ok": false, "error": "no window"})
                }
            }
            "space" => {
                let n = req.get("index").and_then(|i| i.as_u64()).unwrap_or(0) as u32;
                self.switch_desktop(n);
                serde_json::json!({"ok": true})
            }
            "space-next" => {
                let n = (self.current_desktop + 1) % self.desktops;
                self.switch_desktop(n);
                serde_json::json!({"ok": true})
            }
            "space-prev" => {
                let n = (self.current_desktop + self.desktops - 1) % self.desktops;
                self.switch_desktop(n);
                serde_json::json!({"ok": true})
            }
            "activate" => {
                if let Some(w) = target {
                    self.focus(w);
                    serde_json::json!({"ok": true})
                } else {
                    serde_json::json!({"ok": false})
                }
            }
            "show-desktop" => { self.toggle_show_desktop(); serde_json::json!({"ok": true}) }
            "confirm-logout" => { self.open_confirm_logout(); serde_json::json!({"ok": true, "confirming": true}) }
            "desktop-icons" => serde_json::json!({"ok": true, "count": self.desktop_icons.len(),
                "icons": self.desktop_icons.iter().map(|i| serde_json::json!({"x":i.0,"y":i.1,"path":i.4.to_string_lossy()})).collect::<Vec<_>>() }),
            _ => serde_json::json!({"ok": false, "error": "unknown cmd"}),
        }
    }
}


/// Window-button order from metrics.toml
/// window_controls_order ("close,minimise,maximise",
/// any permutation OR subset — Settings offers
/// "Close only", which the old all-three-or-default
/// rule silently ignored while its preview showed
/// one button; round-1 refinement). Unknown/duplicate
/// names are dropped; empty = side default (left:
/// close,min,max; right: min,max,close).
fn window_controls_order(m: &markhor_theme::Metrics) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    for name in m.window_controls_order.split(',') {
        let i = match name.trim() {
            "close" => 0, "minimise" | "minimize" => 1,
            "maximise" | "maximize" => 2, _ => continue,
        };
        if !out.contains(&i) { out.push(i); }
    }
    if out.is_empty() {
        if m.window_controls_side == "right" { vec![1, 2, 0] } else { vec![0, 1, 2] }
    } else { out }
}

/// Traffic cluster width for the configured button
/// subset (draw, title geometry and hit-test agree).
fn traffic_cluster_w(m: &markhor_theme::Metrics) -> i32 {
    let n = window_controls_order(m).len() as i32;
    m.traffic_margin + n * m.traffic_diameter
        + (n - 1).max(0) * m.traffic_gap + m.spacing_md
}

fn main() {
    let (conn, screen) = match markhor_x11::connect() {
        Ok(v) => v,
        Err(e) => {
            markhor_core::log("markhor-wm", &format!("connect failed: {}", e));
            std::process::exit(1);
        }
    };
    let root = markhor_x11::root(&conn, screen);
    // 0.1.4: never let a previous WM's decision stand while
    // this one decides (see clear_comp_decision).
    markhor_x11::clear_comp_decision(&conn, root);
    let atoms = markhor_x11::Atoms::load(&conn).expect("atoms");
    let aux = ChangeWindowAttributesAux::new().event_mask(
        EventMask::SUBSTRUCTURE_REDIRECT
            | EventMask::SUBSTRUCTURE_NOTIFY
            | EventMask::PROPERTY_CHANGE
            | EventMask::BUTTON_PRESS,
    );
    if conn.change_window_attributes(root, &aux).is_err() {
        markhor_core::log("markhor-wm", "another window manager is already running");
        std::process::exit(1);
    }
    let check = markhor_x11::create_window(&conn, root, -100, -100, 1, 1, EventMask::NO_EVENT, true).expect("check");
    markhor_x11::set_window_list(&conn, root, atoms.net_supporting_wm_check, &[check]); // S2-020: was CARDINAL, wmctrl -m failed
    markhor_x11::set_window_list(&conn, check, atoms.net_supporting_wm_check, &[check]);
    markhor_x11::set_str_property(&conn, check, atoms.net_wm_name, atoms.utf8_string, "markhor-wm");
    let supported: Vec<Atom> = vec![
        atoms.net_supported,
        atoms.net_client_list,
        atoms.net_client_list_stacking,
        atoms.net_active_window,
        atoms.net_wm_state,
        atoms.net_wm_desktop,
        atoms.net_current_desktop,
        atoms.net_number_of_desktops,
        atoms.net_workarea,
        atoms.net_frame_extents,
        atoms.net_moveresize_window,
        atoms.wm_protocols,
        // 2026-12-19 toolkit round: handled, so advertised
        // (GTK only sends _NET_WM_MOVERESIZE when listed).
        atoms.net_wm_state_maximized_horz,
        atoms.net_wm_state_maximized_vert,
        atoms.net_wm_state_fullscreen,
        atoms.net_wm_state_hidden,
        atoms.net_wm_state_modal,
        atoms.net_wm_state_above,
        atoms.net_wm_state_skip_taskbar,
        atoms.net_wm_moveresize,
        atoms.net_close_window,
        // Round-4: _NET_WM_PING hung-client detection is
        // implemented (close + ping, Force Quit dialog on
        // no pong), so advertise it — toolkits only answer
        // pings from WMs that list it.
        atoms.net_wm_ping,
        // R85: _NET_WM_SYNC_REQUEST resize pacing implemented.
        atoms.net_wm_sync_request,
        atoms.net_request_frame_extents,
        atoms.net_wm_window_type,
        atoms.net_wm_window_type_dock,
        atoms.net_wm_window_type_desktop,
        atoms.net_wm_window_type_notification,
        atoms.net_wm_window_type_dialog,
        atoms.net_desktop_names,
    ];
    let _ = conn.change_property(
        PropMode::REPLACE,
        root,
        atoms.net_supported,
        AtomEnum::ATOM,
        32,
        supported.len() as u32,
        &supported.iter().flat_map(|a| a.to_ne_bytes()).collect::<Vec<u8>>(),
    );
    markhor_x11::set_cardinal(&conn, root, atoms.net_number_of_desktops, &[1]);
    markhor_x11::set_cardinal(&conn, root, atoms.net_current_desktop, &[0]);
    // r300fix5: publish the (empty) client lists up front.
    // They were only written on first client change, so a
    // tool polling _NET_CLIENT_LIST (wmctrl -lG, the desktop
    // pet every ~1 s) got "Cannot get client list
    // properties" and exited nonzero on an empty desktop.
    markhor_x11::set_window_list(&conn, root, atoms.net_client_list, &[]);
    markhor_x11::set_window_list(&conn, root, atoms.net_client_list_stacking, &[]);
    markhor_x11::set_window_list(&conn, root, atoms.net_active_window, &[0]);

    let xdnd_atoms = markhor_appkit::xdnd::Atoms::load(&conn);
    let theme = LiveTheme::new();
    let cursor_theme_name = theme.theme.cursor_theme.clone();
    let cursor_size_applied = theme.theme.cursor_size;
    let (visual, colormap) = markhor_x11::argb_visual(&conn, screen).expect("ARGB visual");
    let menu = markhor_appkit::context_menu(&conn, screen);
    let mut wm = Wm {
        conn,
        screen,
        visual,
        colormap,
        root,
        atoms,
        clients: HashMap::new(),
        frame_scenes: HashMap::new(),
        frame_forced_at: HashMap::new(),
        frame_last_size: HashMap::new(),
        frame_title_log: HashSet::new(),
        frame_title_w: HashMap::new(),
        frame_of: HashMap::new(),
        shell_wins: Vec::new(),
        shaped_clients: HashSet::new(),
        shaped_checked_at: None,
        shaped_attempts: HashMap::new(),
        anim_snaps: HashMap::new(),
        grip_of: HashMap::new(),
        stacking: Vec::new(),
        active: None,
        drag: Drag::None,
        theme,
        cursors: markhor_x11::CursorTheme::load(&cursor_theme_name),
        cursor_theme_name: cursor_theme_name.clone(),
        cursor_size_applied,
        last_click: (0, 0, 0),
        ignore_unmap: HashSet::new(),
        adopt_held: Vec::new(),
        adopt_release: HashSet::new(),
        hover_cursor: None,
        traffic_hover: None,
        stage_manager: markhor_core::read_toml_json(&markhor_core::config_file("wm.toml"))
            .get("stage_manager").and_then(|v| v.as_bool()).unwrap_or(false),
        stage_hidden: Vec::new(),
        pending_event: None,
        comp: None,
        desktops: persisted_desktops(), // S1-018
        current_desktop: 0,
        mc: None,
        icons: markhor_render::IconCache::new("WhiteSur"),
        wallpaper_pixmap: None,
        wallpaper_picture: None,
        wallpaper_key: None,
        wallpaper_size: (0, 0),
        last_size: (0, 0),
        corner_armed: None,
        corner_poll: std::time::Instant::now(),
        show_desktop_set: Vec::new(),
        settle_until: None,
        settle_windows: Vec::new(),
        last_comp_paint: None,
        anim: None, switch_anim: None, wallpaper_surface: None, wp_fade: None,
        menu,
        kb_grabs: Vec::new(),
        kb_grabbed: Vec::new(),
        kb_keymap: std::collections::HashMap::new(),
        kb_mtime: None,
        kb_poll: std::time::Instant::now(),
        last_anim_tick: std::time::Instant::now(),
        drag_pacer: MotionPacer::default(),
        last_mc_draw: std::time::Instant::now(),
        theme_poll_at: std::time::Instant::now(),
        size_poll_at: std::time::Instant::now(),
        dock_cfg_fingerprint: dock_cfg_fingerprint(&markhor_core::config_file("dock.toml")),
        kb_suspended: false,
        xdnd: xdnd_atoms,
        desktop_hover: None,
        desktop_pending: None,
        desktop_highlight: None,
        desktop_highlight_action: None,
        desktop_win: 0,
        governor: wmcore::Governor::default(),
        frame_draw_size: None,
        switcher: None,
        tile_preview: None,
        osd: None,
        mod_masks: (8, 64, 16),
        saved_geo: load_saved_geo(),
        dock_reserve_cache: std::cell::RefCell::new(None),
        last_workarea: (0, 0, 0, 0),
        corner_cache: std::cell::RefCell::new(None),
        desktop_icons: Vec::new(), desktop_icon_sel: None,
        desktop_icons_stamp: String::new(), desktop_drag: None, desktop_drag_pos: None, confirm_logout: None,
        pending_close: None,
        close_refused: std::collections::HashMap::new(),
        force_quit_dialog: None, paint_count: 0,
    };
    wm.refresh_wallpaper(true);
    wm.publish_workarea();
    {
        let size = wm.theme.theme.cursor_size;
        wm.cursors.apply(&wm.conn, root, "left_ptr", size as u32, &wm.atoms);
    }
    // Manage windows that already exist (WM restart case).
    let existing: Vec<Window> = wm
        .conn
        .query_tree(root)
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|r| r.children)
        .unwrap_or_default();
    for w in existing {
        let viewable = wm
            .conn
            .get_window_attributes(w)
            .ok()
            .and_then(|a| a.reply().ok())
            .map(|attr| !attr.override_redirect
                // S1-010: save-set survivors may come back unmapped
                // (minimised/other-Place); adopt any real client
                // (has WM_CLASS or _NET_WM_DESKTOP), skip stray 1x1s.
                && (attr.map_state == MapState::VIEWABLE
                    || !markhor_x11::window_class(&wm.conn, w).1.is_empty()))
            .unwrap_or(false);
        if viewable {
            wm.frame_client(w);
        }
    }
    markhor_x11::set_cardinal(&wm.conn, root, wm.atoms.net_number_of_desktops, &[wm.desktops]);
    {
        let names = (0..wm.desktops)
            .map(place_name)
            .collect::<Vec<_>>()
            .join("\0");
        let _ = wm.conn.change_property(
            PropMode::REPLACE,
            root,
            wm.atoms.net_desktop_names,
            wm.atoms.utf8_string,
            8,
            names.len() as u32,
            names.as_bytes(),
        );
    }
    // Compositor decision (item I5): the overlay compositor
    // flickers white under software rasterisation (the owner's
    // proot laptop, fixed there by hand with MARKHOR_WM_NO_COMP=1).
    // The DE now decides itself: probe for a DRI render node
    // and the DRI3 extension — both absent under Xvfb/llvmpipe-
    // class servers — and default compositing OFF there. The
    // wm.toml comp_mode token (auto|on|off, Settings →
    // Appearance) overrides the probe; the env kill-switch
    // always wins.
    let comp_mode = markhor_core::read_toml_json(&markhor_core::config_file("wm.toml"))
        .get("comp_mode")
        .and_then(|v| v.as_str())
        .unwrap_or("auto")
        .to_string();
    let dri_render = std::fs::read_dir("/dev/dri")
        .map(|rd| rd.flatten().any(|e| e.file_name().to_string_lossy().starts_with("renderD")))
        .unwrap_or(false);
    let dri3 = wm
        .conn
        .query_extension(b"DRI3")
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|r| r.present)
        .unwrap_or(false);
    let software = !dri_render || !dri3;
    let (want_comp, comp_reason) = if std::env::var("MARKHOR_WM_NO_COMP").is_ok() {
        (false, "env MARKHOR_WM_NO_COMP".to_string())
    } else {
        match comp_mode.as_str() {
            "off" => (false, "wm.toml comp_mode=off".to_string()),
            "on" => (true, "wm.toml comp_mode=on".to_string()),
            _ if software => (
                false,
                format!("auto: software rendering detected (dri_render_node={} dri3={})", dri_render, dri3),
            ),
            _ => (true, "auto: DRI hardware path present".to_string()),
        }
    };
    markhor_core::log(
        "markhor-wm",
        &format!("COMP_DECISION comp={} mode={} reason={}", if want_comp { "on" } else { "off" }, comp_mode, comp_reason),
    );
    match if want_comp {
        comp::Compositor::init(&wm.conn, screen, root)
    } else {
        None
    } {
        Some(c) => {
            markhor_x11::set_cardinal(&wm.conn, root, wm.atoms.markhor_compositor, &[1]);
            if let Ok(cookie) = wm.conn.intern_atom(false, b"_MARKHOR_COMP_OFF") {
                if let Ok(rep) = cookie.reply() {
                    markhor_x11::set_cardinal(&wm.conn, root, rep.atom, &[0]);
                }
            }
            markhor_x11::set_window_list(&wm.conn, root, wm.atoms.markhor_compositor_overlay, &[c.overlay]);
            let _ = wm.conn.map_window(c.overlay);
            // Track every existing window.
            let mut all: Vec<Window> = Vec::new();
            fn walk(conn: &Conn, parent: Window, out: &mut Vec<Window>) {
                if let Ok(t) = conn.query_tree(parent) {
                    if let Ok(r) = t.reply() {
                        for ch in r.children {
                            out.push(ch);
                            walk(conn, ch, out);
                        }
                    }
                }
            }
            walk(&wm.conn, root, &mut all);
            let mut c = c;
            if let Some(pic) = wm.wallpaper_picture {
                c.set_background_picture(Some(pic));
            }
            for w in all {
                c.track(&wm.conn, w);
            }
            wm.comp = Some(c);
        }
        None => {
            markhor_x11::set_cardinal(&wm.conn, root, wm.atoms.markhor_compositor, &[0]);
            // Item I5: shell components paint wallpaper backdrops
            // behind their cards when this flag is set.
            if let Ok(cookie) = wm.conn.intern_atom(false, b"_MARKHOR_COMP_OFF") {
                if let Ok(rep) = cookie.reply() {
                    markhor_x11::set_cardinal(&wm.conn, root, rep.atom, &[1]);
                }
            }
            if want_comp {
                markhor_core::log("markhor-wm", "COMPOSITOR_OFF (extensions unavailable)");
            } else {
                markhor_core::log("markhor-wm", "COMPOSITOR_OFF (by COMP_DECISION)");
            }
        }
    }
    wm.create_desktop_window();
    wm.draw_desktop_icons(true);
    // Corner grips were created during initial manage, before
    // the compositor decision: hide them if compositing won.
    wm.sync_all_grips();
    // Global shortcuts (item N8): grabbed from keybindings.toml
    // (defaults + Settings overrides), reloaded live on change.
    // This replaces the old hard-coded keycode grabs (keycode 73
    // was labelled F3 but is not F3 on evdev layouts — bindings
    // are resolved by keysym now).
    wm.grab_bindings();
    // Fresh login must have a focus window before the user
    // touches anything (see focus_desktop): a pre-existing
    // client if one was adopted, else the desktop.
    wm.focus_fallback("startup");
    let (sw, sh) = markhor_x11::screen_size(&wm.conn, screen);
    println!("WM_READY screen={}x{}", sw, sh);
    markhor_core::log("markhor-wm", &format!("WM_READY screen={}x{}", sw, sh));
    let _ = wm.conn.flush();

    // IPC queue.
    // S1-023: synchronous replies -- unknown/failed commands
    // report ok:false instead of a lying queued ack.
    let queue: std::sync::Arc<std::sync::Mutex<Vec<(serde_json::Value, std::sync::mpsc::Sender<serde_json::Value>)>>> =
        std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    // Wake pipe (perf 2026-12-23): IPC cuts the idle socket
    // wait short instead of landing at the next timeout.
    let wake_pipe = markhor_x11::WakePipe::new();
    {
        let q = queue.clone();
        let waker = wake_pipe.as_ref().map(|p| p.waker());
        markhor_ipc::serve_background("wm", move |req| {
            let (tx, rx) = std::sync::mpsc::channel();
            q.lock().unwrap().push((req, tx));
            if let Some(w) = waker { w.wake(); }
            rx.recv_timeout(std::time::Duration::from_secs(3))
                .unwrap_or_else(|_| serde_json::json!({"ok": false, "error": "wm did not reply"}))
        });
    }

    loop {
        // Drain IPC.
        let pending: Vec<_> = {
            let mut q = queue.lock().unwrap();
            q.drain(..).collect()
        };
        for (req, tx) in pending {
            let resp = wm.ipc(&req);
            let _ = tx.send(resp);
        }
        // v0.0.229: wallpaper state lives in
        // wallpapers.toml, which the theme poll does not
        // watch — check the spec on the same 250 ms tick
        // (cache-key compare; no re-render when unchanged)
        // so a Settings/Photos Set repaints the desktop
        // live even without the reload IPC.
        let theme_changed =
            if wm.theme_poll_at.elapsed() >= std::time::Duration::from_millis(250) {
                wm.theme_poll_at = std::time::Instant::now();
                wm.refresh_wallpaper(false);
                wm.draw_desktop_icons(false);
                wm.theme.poll()
            } else {
                false
            };
        if theme_changed {
            // Item P4 + S14-139/140/171: a cursor theme OR
            // size change applies live to root, frames, shell
            // and running apps — not only new windows.
            if wm.theme.theme.cursor_theme != wm.cursor_theme_name
                || wm.theme.theme.cursor_size != wm.cursor_size_applied
            {
                wm.redress_cursors();
            }
            if let Some(c) = &mut wm.comp {
                c.request_full();
            }
            wm.refresh_wallpaper(false);
            wm.relayout_maximised();
            // v0.0.151: client background pixels follow the
            // theme surface (light<->dark expose fill).
            let surface_px = wm.theme.theme.colors.surface_pixel();
            for cl in wm.clients.values() {
                if markhor_x11::geometry(&wm.conn, cl.win).map(|g| g.depth) == Some(24) {
                    markhor_x11::set_background_pixel(&wm.conn, cl.win, surface_px);
                }
                markhor_x11::set_background_pixel(&wm.conn, cl.frame, 0xff00_0000 | surface_px);
            }
            let wins: Vec<Window> = wm.clients.keys().copied().collect();
            for w in wins {
                wm.layout(w);
            }
        }
        // Live RANDR resize (v0.0.9 item A): the root size changed
        // under us (xrandr, an RDP client resize) — rebuild the
        // wallpaper at the new size, re-clamp every window into the
        // new screen, republish the workarea and repaint fully.
        // Panel/Dock/widgets watch the same live size themselves.
        if wm.size_poll_at.elapsed() >= std::time::Duration::from_millis(500) {
            wm.size_poll_at = std::time::Instant::now();
            // v0.0.211: dock.toml changes (auto-hide toggle,
            // icon size) change the reserved band — re-layout
            // maximised windows against the new work area.
            // v0.0.225: fingerprint compare (no is_some
            // guard) — first creation, deletion and
            // same-tick rewrites all relayout. Then a
            // change-gated repair sweep so any geometry
            // drift under a maximised/fullscreen flag is
            // fixed within 500 ms even without a config
            // change.
            let wa = wm.workarea();
            if wm.last_workarea != (0, 0, 0, 0) && wa != wm.last_workarea {
                println!("WORKAREA_CHANGED {:?} -> {:?}", wm.last_workarea, wa);
                wm.publish_workarea();
                wm.relayout_maximised();
            }
            wm.last_workarea = wa;
            let dock_fp = dock_cfg_fingerprint(&markhor_core::config_file("dock.toml"));
            if dock_fp != wm.dock_cfg_fingerprint {
                wm.dock_cfg_fingerprint = dock_fp;
                println!("DOCK_CFG_CHANGED relayout");
                wm.relayout_maximised();
            } else {
                wm.enforce_maximised_fullscreen(false);
            }
            let cur = markhor_x11::screen_size(&wm.conn, wm.screen);
            if wm.last_size == (0, 0) {
                wm.last_size = cur;
            } else if cur != wm.last_size {
                wm.last_size = cur;
                let (sw, sh) = (cur.0 as i32, cur.1 as i32);
                if wm.desktop_win != 0 {
                    let _ = wm.conn.configure_window(
                        wm.desktop_win,
                        &ConfigureWindowAux::new()
                            .x(0)
                            .y(0)
                            .width(cur.0 as u32)
                            .height(cur.1 as u32),
                    );
                    use x11rb::protocol::shape::{self, SK, SO};
                    let full = [Rectangle { x: 0, y: 0, width: cur.0, height: cur.1 }];
                    let _ = shape::rectangles(
                        &wm.conn,
                        SO::SET,
                        SK::INPUT,
                        ClipOrdering::UNSORTED,
                        wm.desktop_win,
                        0,
                        0,
                        &full,
                    );
                }
                wm.refresh_wallpaper(false);
                wm.publish_workarea();
                let wins: Vec<Window> = wm.clients.keys().copied().collect();
                for w in wins {
                    if let Some(mut cl) = wm.clients.get(&w).cloned() {
                        // v0.0.225: fullscreen wins over
                        // maximised on resize (was checked
                        // second, so a maximised+fullscreen
                        // window got workarea geometry).
                        if cl.fullscreen {
                            cl.x = 0;
                            cl.y = wm.tb_for(&cl);
                            cl.w = sw.max(1) as u32;
                            cl.h = (sh - wm.tb_for(&cl)).max(1) as u32;
                            wm.clients.insert(w, cl);
                        } else if cl.maximised {
                            let (x, y, ww, hh) = wm.workarea();
                            cl.x = x;
                            cl.y = y + wm.tb_for(&cl);
                            cl.w = ww;
                            cl.h = hh.saturating_sub(wm.tb_for(&cl) as u32);
                            wm.clients.insert(w, cl);
                        } else {
                            // Clamp: never wider/taller than the
                            // screen, never fully off-screen.
                            cl.w = cl.w.min(sw.max(1) as u32);
                            cl.h = cl.h.min((sh - wm.tb_for(&cl)).max(1) as u32);
                            cl.x = cl.x.clamp(0, (sw - cl.w as i32).max(0));
                            cl.y = cl.y.clamp(wm.tb_for(&cl), (sh - cl.h as i32).max(wm.tb_for(&cl)));
                            wm.clients.insert(w, cl);
                        }
                    }
                    wm.layout(w);
                }
                if let Some(c) = &mut wm.comp {
                    c.request_full();
                }
                println!("SCREEN_RESIZED {}x{}", cur.0, cur.1);
                markhor_core::log("markhor-wm", &format!("SCREEN_RESIZED {}x{}", cur.0, cur.1));
            }
        }
        // Item N8 live reload: a Settings rebind rewrites
        // keybindings.toml; pick it up within ~1 s and re-grab.
        // While Settings is capturing (fresh _MARKHOR_KB_CAPTURE),
        // all grabs are dropped so the chord reaches it; a
        // capture flag older than 120 s is stale (Settings
        // died mid-capture) and grabs return.
        if wm.kb_poll.elapsed() >= std::time::Duration::from_millis(1000) {
            wm.kb_poll = std::time::Instant::now();
            // Focus heal (see focus_desktop): None focus means
            // no passive grab can ever fire. Only None is
            // reclaimed — a real window (app, menu, lock,
            // desktop) is never stolen from.
            if wm.conn.get_input_focus().ok().and_then(|c| c.reply().ok())
                .map(|r| r.focus == 0).unwrap_or(false) {
                match wm.active.filter(|a| wm.clients.contains_key(a)) {
                    Some(a) => wm.focus(a),
                    None => wm.focus_fallback("focus-none-heal"),
                }
            }
            let capture_since: u32 = (|| {
                let atom = wm.conn.intern_atom(false, b"_MARKHOR_KB_CAPTURE").ok()?.reply().ok()?.atom;
                let rep = wm.conn.get_property(false, wm.root, atom, x11rb::protocol::xproto::AtomEnum::CARDINAL, 0, 1).ok()?.reply().ok()?;
                rep.value32().and_then(|mut v| v.next())
            })()
            .unwrap_or(0);
            let now_secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as u32)
                .unwrap_or(0);
            let capturing = capture_since != 0 && now_secs.saturating_sub(capture_since) < 120;
            if capturing && !wm.kb_suspended {
                for (code, mods) in std::mem::take(&mut wm.kb_grabbed) {
                    let _ = wm.conn.ungrab_key(code, wm.root, mods.into());
                }
                wm.kb_suspended = true;
                println!("KEYBINDS_SUSPENDED (settings capture)");
                markhor_core::log("markhor-wm", "KEYBINDS_SUSPENDED");
                let _ = wm.conn.flush();
            } else if !capturing && wm.kb_suspended {
                wm.kb_suspended = false;
                wm.grab_bindings();
                println!("KEYBINDS_RESUMED count={}", wm.kb_grabs.len());
            } else if !capturing && markhor_core::keybinds::mtime() != wm.kb_mtime {
                wm.grab_bindings();
                println!("KEYBINDS_RELOADED count={}", wm.kb_grabs.len());
            }
        }
        // Hot corners (v0.0.9): poll the pointer ~6x/s; entering a
        // 6 px corner zone fires its corners.toml action once
        // (edge-triggered — the pointer must leave to re-arm).
        if wm.corner_poll.elapsed() >= std::time::Duration::from_millis(150) {
            wm.corner_poll = std::time::Instant::now();
            // R270: OSD auto-hide after 1.2s.
            if wm.osd.map(|(_, at)| at.elapsed() >= std::time::Duration::from_millis(1200)).unwrap_or(false) {
                wm.hide_osd();
            }
            let actions = {
                let mut cache = wm.corner_cache.borrow_mut();
                match &*cache {
                    Some((t, v)) if t.elapsed() < std::time::Duration::from_secs(1) => v.clone(),
                    _ => { let v = Wm::corner_actions(); *cache = Some((std::time::Instant::now(), v.clone())); v }
                }
            };
            if actions.iter().any(|a| a != "none") {
                // Read the pointer position into plain values first:
                // firing a corner mutably borrows the WM.
                let pointer = wm
                    .conn
                    .query_pointer(wm.root)
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .map(|r| (r.root_x as i32, r.root_y as i32));
                if let Some((px, py)) = pointer {
                    {
                        let (sw, sh) = markhor_x11::screen_size(&wm.conn, wm.screen);
                        let (sw, sh) = (sw as i32, sh as i32);
                        let zone = if px <= 6 && py <= 6 {
                            Some(0)
                        } else if px >= sw - 7 && py <= 6 {
                            Some(1)
                        } else if px <= 6 && py >= sh - 7 {
                            Some(2)
                        } else if px >= sw - 7 && py >= sh - 7 {
                            Some(3)
                        } else {
                            None
                        };
                        match zone {
                            Some(idx) if wm.corner_armed != Some(idx) => {
                                wm.corner_armed = Some(idx);
                                let action = actions[idx].clone();
                                if action != "none" {
                                    wm.fire_hot_corner(idx, &action);
                                }
                            }
                            None => wm.corner_armed = None,
                            _ => {}
                        }
                    }
                }
            } else if wm.corner_armed.is_some() {
                wm.corner_armed = None;
            }
        }
        wm.desktop_xdnd_tick();
        wm.adopt_hold_tick();
        wm.tick_anim();
        // v0.0.36: a paced drag position parked by the reduced
        // profile applies as soon as its interval elapses. The
        // loop wakes at least every 8 ms (the idle sleep
        // below), so pending motion is never stranded; a queued
        // ButtonRelease is handled after this and applies the
        // final position itself if still pending.
        if let Some((mx, my)) = wm.drag_pacer.take_due(std::time::Instant::now()) {
            if !matches!(wm.drag, Drag::None) {
                wm.handle_motion(mx, my);
            }
        }
        let event = match wm.pending_event.take() {
            Some(e) => e,
            None => match wm.conn.poll_for_event() {
                Ok(Some(e)) => e,
                Ok(None) => {
                    // Block on the X socket + IPC wake pipe
                    // (perf 2026-12-23): 8 ms while
                    // motion/paint is pending, 50 ms truly
                    // idle — input and IPC wake instantly, so
                    // the longer idle timeout only sets the
                    // periodic-poll cadence (corner 150 ms,
                    // theme 250 ms, size 500 ms gates).
                    let busy = wm.anim.is_some() || wm.switch_anim.is_some()
                        || wm.wp_fade.is_some()
                        || wm.comp.as_ref().map(|c| c.dirty).unwrap_or(false)
                        || !matches!(wm.drag, Drag::None);
                    let extra: &[i32] = match &wake_pipe {
                        Some(p) => &[p.read_fd()],
                        None => &[],
                    };
                    markhor_x11::wait_readable_fds(&wm.conn, extra, if busy { 8 } else { 50 });
                    if let Some(p) = &wake_pipe { p.drain(); }
                    // v0.0.151: a paced compositor paint or a
                    // settle expiry must not wait for input.
                    wm.sync_tick();
                    wm.paint_compositor();
                    continue;
                }
                Err(_) => break,
            },
        };
        // Item I1: an open desktop context menu claims events
        // before anything else in the WM.
        if wm.menu.is_open() {
            // 2026-12-30 owner (19) ROOT CAUSE: a press on a
            // client while the menu was open arrives FROZEN
            // by the passive SYNC button grab; the menu
            // consumed/closed and `continue` skipped
            // allow_events, freezing the pointer for the
            // rest of the session — old window image stayed,
            // content clicks dead. Any claimed client press
            // must thaw (ASYNC: menu swallows the click,
            // macOS-style, but the pointer lives).
            let frozen_client_press = match &event {
                Event::ButtonPress(e) => wm.clients.contains_key(&e.event),
                _ => false,
            };
            let press_win = match &event {
                Event::ButtonPress(e) if wm.clients.contains_key(&e.event) => Some(e.event),
                _ => None,
            };
            match wm.menu.handle_event(&wm.conn, &event) {
                markhor_appkit::menu::Outcome::Action(a) => {
                    if frozen_client_press {
                        let _ = wm.conn.allow_events(Allow::ASYNC_POINTER, Time::CURRENT_TIME);
                    }
                    wm.desktop_menu_action(&a);
                    let _ = wm.conn.flush();
                    continue;
                }
                markhor_appkit::menu::Outcome::Closed | markhor_appkit::menu::Outcome::Consumed => {
                    if frozen_client_press {
                        // Focus the clicked client too: the
                        // release still lands in it, and
                        // active-window/keyboard focus must
                        // agree with where input goes (19).
                        if let Some(w) = press_win {
                            wm.focus(w);
                        }
                        let _ = wm.conn.allow_events(Allow::ASYNC_POINTER, Time::CURRENT_TIME);
                        println!("MENU_PRESS_DISMISS focus={:?} pointer thawed", press_win);
                    }
                    let _ = wm.conn.flush();
                    continue;
                }
                markhor_appkit::menu::Outcome::Ignored => {}
            }
        }
        // Same frozen-press guard for the other WM overlays:
        // a client press while the switcher / Mission Deck /
        // logout confirm is open must dismiss the overlay
        // and thaw, never replay into the app under a live
        // keyboard grab (switcher) or leave the overlay
        // painted over a focused window (stale image).
        // R266: click a switcher cell to select + commit.
        if let Event::ButtonPress(e) = &event {
            if let Some(sw) = &wm.switcher {
                if e.event == sw.win {
                    let cols = ((sw.rect.2 - 24) / sw.cell.0.max(1)).max(1);
                    if let Some(idx) = wmcore::switcher_cell_at(
                        e.event_x as i32, e.event_y as i32, cols, sw.cell, sw.wins.len()) {
                        if let Some(sw) = &mut wm.switcher { sw.sel = idx; }
                        wm.close_switcher(true);
                        continue;
                    }
                }
            }
        }
        if let Event::ButtonPress(e) = &event {
            if wm.clients.contains_key(&e.event)
                && (wm.switcher.is_some() || wm.mc.is_some()
                    || wm.confirm_logout.is_some())
            {
                wm.focus(e.event);
                let _ = wm.conn.allow_events(Allow::ASYNC_POINTER, Time::CURRENT_TIME);
                if wm.switcher.is_some() {
                    wm.close_switcher(false);
                }
                if wm.mc.is_some() {
                    wm.close_mission_control();
                }
                if wm.confirm_logout.is_some() {
                    wm.close_confirm_logout();
                }
                println!("OVERLAY_PRESS_DISMISS win={:#x} pointer thawed", e.event);
                let _ = wm.conn.flush();
                continue;
            }
        }
        match event {
            Event::MapRequest(e) => wm.frame_client(e.window),
            Event::CreateNotify(e) => {
                if let Some(c) = &mut wm.comp {
                    c.track(&wm.conn, e.window);
                    c.dirty = true;
                }
            }
            Event::MapNotify(e) => {
                wm.arm_settle(Some(e.window));
                if let Some(c) = &mut wm.comp {
                    c.track(&wm.conn, e.window);
                    // A newly mapped window must appear even if its
                    // first damage raced our tracking: repaint its box.
                    c.note_window(e.window);
                    c.dirty = true;
                }
                // Redraw decorations on MapNotify, not only at MapRequest
                // time: with Composite redirection, PutImages issued
                // during the framing sequence can land before the server
                // has finalised the frame's backing pixmap and are lost
                // (titlebar stayed blank until an unrelated later redraw).
                // By MapNotify the window is fully realised and the draw
                // sticks.
                if let Some(&win) = wm.frame_of.get(&e.window) {
                    wm.draw_frame_forced(win);
                } else if wm.clients.contains_key(&e.window) {
                    wm.draw_frame_forced(e.window);
                }
            }
            Event::ConfigureNotify(e) => {
                // A configure can make the server replace the
                // window's backing pixmap (the named picture then
                // shows a stale band of the window forever — seen
                // as a transparent strip through markhor-settings after a
                // theme-poll relayout).  Settle region-scoped
                // (v0.0.151); full paint debounced to expiry.
                wm.arm_settle(Some(e.window));
                if let Some(c) = &mut wm.comp {
                    c.invalidate(&wm.conn, e.window);
                    c.invalidate_shape(&wm.conn, e.window);
                    c.note_window(e.window);
                    c.dirty = true;
                }
                // The server finalises a window's backing pixmap when a
                // configure completes; decorations drawn during the
                // initial map/configure burst can land in a pixmap that
                // is then replaced. Redrawing on ConfigureNotify (of the
                // frame or its client) puts the titlebar into the final
                // pixmap — the same reason a later manual relayout always
                // worked. v0.0.41: force only inside the burst (no
                // forced present yet, or one within 700 ms — map,
                // resize layout); a later stacking-only configure
                // (focus raise) preserves the pixmap, and forcing
                // there re-presented the whole frame on every focus
                // change, defeating the titlebar scene.
                let target = wm
                    .frame_of
                    .get(&e.window)
                    .copied()
                    .or_else(|| wm.clients.contains_key(&e.window).then_some(e.window));
                let busy = target.map(|win| wm.anim.as_ref().map(|a| a.win) == Some(win)
                    || matches!(&wm.drag, Drag::Resize { win: w, .. } if *w == win)).unwrap_or(false);
                if let Some(win) = target.filter(|_| !busy) {
                    let burst = wm
                        .frame_forced_at
                        .get(&win)
                        .map(|t| t.elapsed() < std::time::Duration::from_millis(700))
                        .unwrap_or(true);
                    if burst {
                        wm.draw_frame_forced(win);
                    } else {
                        wm.draw_frame(win);
                    }
                }
            }
            Event::DamageNotify(e) => {
                if let Some(c) = &mut wm.comp {
                    c.note_damage(e.damage);
                    // 2026-12-19: damage is CONTENT, same pixmap.
                    // Invalidating here (and again per paint) forced
                    // a name-pixmap + synchronous GetGeometry round
                    // trip per window per frame. ConfigureNotify —
                    // the event that actually replaces a pixmap —
                    // still invalidates.
                    c.damage_count += 1;
                    let n = c.damage_count;
                    c.dirty = true;
                    markhor_x11::set_cardinal(&wm.conn, wm.root, wm.atoms.markhor_damage_count, &[n as u32]);
                }
            }
            Event::MappingNotify(_) => {
                // R31: keyboard layout changed (setxkbmap /
                // Settings language switch). kb_keymap was
                // loaded once and never invalidated, so grabs
                // stayed on the old layout's keycodes and
                // event matching used stale keysyms forever.
                wm.kb_keymap.clear();
                wm.load_keymap();
                wm.grab_bindings();
                markhor_core::log("markhor-wm", "KEYMAP_RELOADED layout change, bindings re-grabbed");
            }
            Event::KeyPress(e) => {
                // Item N8: dispatch through the configurable
                // bindings table. The stored keysym is compared
                // against both shift levels of the pressed
                // keycode so bindings like ctrl+shift+3 match
                // the digit keysym (not the shifted '#').
                let state = wm.mods_to_canonical(u16::from(e.state));
                let syms = wm.kb_keymap.get(&e.detail).cloned().unwrap_or_default();
                if wm.force_quit_dialog.is_some() && syms.first() == Some(&0xff1b) {
                    wm.close_force_quit_dialog();
                } else if wm.confirm_logout.is_some() && syms.first() == Some(&0xff1b) {
                    wm.close_confirm_logout();
                } else if state == markhor_core::keybinds::MOD_CTRL && syms.first() == Some(&('q' as u32))
                    && wm.clients.get(&e.event).map(|c| first_party(&c.class, &c.instance)).unwrap_or(false) {
                    wm.close_client(e.event); // S15-019 Ctrl+Q
                } else if wm.switcher.is_some() {
                    match syms.first().copied() {
                        Some(0xff1b) => wm.close_switcher(false),          // Esc
                        Some(0xff0d) => wm.close_switcher(true),           // Return
                        Some(0xff09) | Some(0xfe20) =>                      // Tab / ISO_Left_Tab
                            wm.step_switcher(state & markhor_core::keybinds::MOD_SHIFT == 0),
                        Some(0xff51) => wm.step_switcher(false),
                        Some(0xff53) => wm.step_switcher(true),
                        Some(0xff52) => wm.step_switcher_grid(-1), // Up
                        Some(0xff54) => wm.step_switcher_grid(1),  // Down
                        Some(0xff50) => wm.jump_switcher(false),   // Home
                        Some(0xff57) => wm.jump_switcher(true),    // End
                        _ => {}
                    }
                } else if wm.mc.is_some() {
                    // Mission Control keyboard: arrows move
                    // the selection spatially, Tab cycles,
                    // Enter activates, Delete closes, + adds
                    // a Place, 1-9 switch Place, Esc exits.
                    let sym = syms.first().copied().unwrap_or(0);
                    let tiles: Vec<(i32, i32, i32, i32, u32)> = wm.mc.as_ref()
                        .map(|mc| mc.tiles.clone()).unwrap_or_default();
                    let sel = wm.mc.as_ref().and_then(|mc| mc.sel)
                        .filter(|w| tiles.iter().any(|t| t.4 == *w))
                        .or_else(|| tiles.first().map(|t| t.4));
                    match sym {
                        0xff1b => wm.close_mission_control(),
                        0xff0d => {
                            if let Some(w) = sel {
                                wm.close_mission_control();
                                if let Some(d) = wm.clients.get(&w).map(|c| c.desktop) {
                                    wm.switch_desktop(d);
                                }
                                wm.focus(w);
                                println!("MC_KEY_ACTIVATE win={:#x}", w);
                            }
                        }
                        0xffff | 0xff08 => { // Delete / Backspace
                            if let Some(w) = sel {
                                wm.close_client(w);
                                if let Some(mc) = &mut wm.mc {
                                    mc.closed.insert(w);
                                    mc.sel = None;
                                }
                                println!("MC_KEY_CLOSE win={:#x}", w);
                                wm.draw_mission_control();
                            }
                        }
                        0xff09 | 0xfe20 => { // Tab cycle
                            if !tiles.is_empty() {
                                let i = sel.and_then(|w| tiles.iter().position(|t| t.4 == w)).unwrap_or(0);
                                let step = if sym == 0xfe20 { tiles.len() - 1 } else { 1 };
                                let next = tiles[(i + step) % tiles.len()].4;
                                if let Some(mc) = &mut wm.mc { mc.sel = Some(next); }
                                wm.draw_mission_control();
                            }
                        }
                        0xff51 | 0xff53 | 0xff52 | 0xff54 => {
                            let (dx, dy) = match sym {
                                0xff51 => (-1, 0), 0xff53 => (1, 0),
                                0xff52 => (0, -1), _ => (0, 1),
                            };
                            if let Some(cur) = sel {
                                if let Some(next) = mc_spatial_step(&tiles, cur, dx, dy) {
                                    if let Some(mc) = &mut wm.mc { mc.sel = Some(next); }
                                    println!("MC_KEY_SELECT win={:#x}", next);
                                    wm.draw_mission_control();
                                }
                            }
                        }
                        0x2b | 0x3d => { // + / =
                            wm.add_desktop();
                            wm.draw_mission_control();
                        }
                        0x31..=0x39 => {
                            let d = sym - 0x31;
                            if d < wm.desktops {
                                wm.close_mission_control();
                                wm.switch_desktop(d);
                            }
                        }
                        _ => {}
                    }
                } else {
                    let fired = wm
                        .kb_grabs
                        .iter()
                        .find(|(_, m, ks, c)| {
                            *m == state && *c == e.detail && syms.iter().take(2).any(|s| s == ks)
                        })
                        .map(|t| (t.0.clone(), t.1));
                    if let Some((action, mods)) = fired {
                        wm.run_key_action(&action, mods);
                    }
                }
            }
            Event::KeyRelease(e) => {
                // Switcher commits when its modifier is released.
                if let Some(sw) = &wm.switcher {
                    let syms = wm.kb_keymap.get(&e.detail).cloned().unwrap_or_default();
                    let released_alt = syms.iter().any(|s| [0xffe9, 0xffea, 0xffe7, 0xffe8].contains(s));
                    let released_super = syms.iter().any(|s| [0xffeb, 0xffec].contains(s));
                    let released_ctrl = syms.iter().any(|s| [0xffe3, 0xffe4].contains(s));
                    let want = sw.modifier;
                    if (want == markhor_core::keybinds::MOD_ALT && released_alt)
                        || (want == markhor_core::keybinds::MOD_CTRL && released_ctrl)
                        || (want == markhor_core::keybinds::MOD_SUPER && released_super) {
                        wm.close_switcher(true);
                    }
                }
            }
            Event::UnmapNotify(e) => {
                // v0.0.58: an unmapped frame's backing pixmap
                // may be recreated undefined on remap
                // (minimise/restore, desktop switch) — forget
                // the presented size so the next draw clears
                // the whole frame alpha again.
                if let Some(&win) = wm.frame_of.get(&e.window) {
                    wm.frame_last_size.remove(&win);
                }
                if let Some(c) = &mut wm.comp {
                    c.invalidate_shape(&wm.conn, e.window);
                    // v0.0.53: repaint the vacated area (incl.
                    // shadow margin) NOW — settle full paints
                    // only run when dirty, and unmap never set
                    // it, so a closed popover's last frame could
                    // linger in the overlay indefinitely.
                    if let Some(g) = markhor_x11::geometry(&wm.conn, e.window) {
                        c.note_rect(g.x as i32, g.y as i32, g.width as i32, g.height as i32);
                    }
                    c.dirty = true;
                }
                // Any unmap can leave a ghost in the overlay (the
                // area below needs a repaint the damage stream does
                // not always describe): settle (region now, full
                // on expiry, v0.0.151).
                wm.arm_settle(Some(e.window));
                if wm.clients.contains_key(&e.window) && !wm.ignore_unmap.remove(&e.window) {
                    // Client withdrew itself.
                    let frame = wm.clients.get(&e.window).map(|c| c.frame);
                    wm.unframe(e.window);
                    let _ = frame;
                }
            }
            Event::DestroyNotify(e) => {
                if let Some(c) = &mut wm.comp {
                    c.invalidate_shape(&wm.conn, e.window);
                    // v0.0.53: geometry is gone with the window;
                    // the settle full paint covers the vacated
                    // area, but only if dirty — set it (it was
                    // set) and arm settle like unmap.
                    c.untrack(&wm.conn, e.window);
                    c.dirty = true;
                }
                wm.arm_settle(None);
                if wm.clients.contains_key(&e.window) {
                    wm.unframe(e.window);
                }
            }
            Event::ConfigureRequest(e) => {
                // v0.0.225: maximised/fullscreen geometry is
                // WM-owned — a client ConfigureRequest must
                // not slide the window under the Dock while
                // the flag stays set. Ignore the geometry
                // fields and re-assert (layout() re-configures
                // frame+client, which is the synthetic reply).
                if wm.clients.get(&e.window)
                    .map(|c| c.maximised || c.fullscreen).unwrap_or(false)
                {
                    println!("CONFIGURE_REQUEST_IGNORED_MAXIMISED win={}", e.window);
                    wm.enforce_maximised_fullscreen(false);
                    wm.layout(e.window);
                } else if let Some(c) = wm.clients.get(&e.window).cloned() {
                    let mut c = c;
                    if std::env::var("MARKHOR_WM_DEBUG").is_ok() {
                        println!("CONFIGURE_REQUEST win={:#x} mask={:?} x={} y={} w={} h={} cur={},{} csd={}",
                            e.window, e.value_mask, e.x, e.y, e.width, e.height, c.x, c.y, c.csd);
                    }
                    if e.value_mask.contains(ConfigWindow::X) {
                        c.x = e.x as i32;
                    }
                    if e.value_mask.contains(ConfigWindow::Y) {
                        // ICCCM NW gravity: y is the FRAME
                        // top, not the client. Proved with a
                        // GTK probe (2026-12-19): gtk_window_move
                        // (80,120) sends y=120 and expects
                        // get_position()=120, so the client sits
                        // one titlebar below it. Dropping the
                        // titlebar (the audit's "creep" reading,
                        // which trusted wmctrl -lG's extents-
                        // adjusted report) put every restoring
                        // app 28 px too high. CSD tb is 0, so
                        // CSD windows get exactly what they ask.
                        c.y = e.y as i32 + wm.tb_for(&c);
                    }
                    let rw = if e.value_mask.contains(ConfigWindow::WIDTH) { e.width as i64 } else { c.w as i64 };
                    let rh = if e.value_mask.contains(ConfigWindow::HEIGHT) { e.height as i64 } else { c.h as i64 };
                    (c.w, c.h) = wm.clamp_for(&c, rw, rh);
                    wm.clients.insert(e.window, c);
                    wm.layout(e.window);
                } else {
                    let aux = ConfigureWindowAux::from_configure_request(&e);
                    let _ = wm.conn.configure_window(e.window, &aux);
                }
            }
            Event::ClientMessage(e) => {
                let data = e.data.as_data32();
                if e.type_ == wm.atoms.wm_protocols
                    && data[0] == wm.atoms.net_wm_ping
                {
                    // _NET_WM_PING pong (round-4): the client
                    // is alive. Stand down the hung path; if
                    // the dialog already showed, it recovered
                    // — dismiss it.
                    let win = data[2];
                    println!("WM_PONG win={:#x}", win);
                    if let Some(pc) = &mut wm.pending_close {
                        if pc.win == win { pc.pong = true; }
                    }
                    if wm.force_quit_dialog.as_ref().map(|d| d.1) == Some(win) {
                        wm.close_force_quit_dialog();
                    }
                } else if e.type_ == wm.xdnd.enter
                    || e.type_ == wm.xdnd.position
                    || e.type_ == wm.xdnd.leave
                    || e.type_ == wm.xdnd.drop
                {
                    wm.handle_desktop_xdnd(&e);
                } else if e.type_ == wm.atoms.net_active_window {
                    if wm.clients.contains_key(&e.window) {
                        wm.focus(e.window);
                    }
                } else if e.type_ == wm.atoms.net_wm_state {
                    // EWMH actions 0=REMOVE 1=ADD 2=TOGGLE
                    // (ewmh_state_on). Maximised is handled
                    // ONCE even when HORZ+VERT arrive together:
                    // per-atom handling made TOGGLE flip twice
                    // and land back where it started.
                    let action = data[0];
                    let atoms = [data[1], data[2]];
                    if atoms.iter().any(|a| *a == wm.atoms.net_wm_state_maximized_horz
                        || *a == wm.atoms.net_wm_state_maximized_vert)
                    {
                        let cur = wm.clients.get(&e.window).map(|c| c.maximised).unwrap_or(false);
                        wm.set_maximised(e.window, ewmh_state_on(action, cur));
                    }
                    if atoms.contains(&wm.atoms.net_wm_state_fullscreen) {
                        let cur = wm.clients.get(&e.window).map(|c| c.fullscreen).unwrap_or(false);
                        wm.set_fullscreen(e.window, ewmh_state_on(action, cur));
                    }
                    if atoms.contains(&wm.atoms.net_wm_state_hidden) {
                        let cur = wm.clients.get(&e.window).map(|c| c.minimised).unwrap_or(false);
                        wm.set_minimised(e.window, ewmh_state_on(action, cur));
                    }
                    if atoms.contains(&wm.atoms.net_wm_state_modal) {
                        let cur = wm.clients.get(&e.window).map(|c| c.modal).unwrap_or(false);
                        if let Some(c) = wm.clients.get_mut(&e.window) { c.modal = ewmh_state_on(action, cur); }
                        if let Some(c) = wm.clients.get(&e.window).cloned() { wm.set_wm_state(&c); }
                    }
                    if atoms.contains(&wm.atoms.net_wm_state_above) {
                        let cur = wm.clients.get(&e.window).map(|c| c.above).unwrap_or(false);
                        if let Some(c) = wm.clients.get_mut(&e.window) { c.above = ewmh_state_on(action, cur); }
                        if let Some(c) = wm.clients.get(&e.window).cloned() { wm.set_wm_state(&c); }
                        wm.raise_above_windows();
                    }
                } else if e.type_ == wm.atoms.wm_change_state {
                    // ICCCM app-requested minimise/restore:
                    // gtk_window_iconify, Qt showMinimized,
                    // Firefox, xdotool windowminimize. Never
                    // handled before, so every CSD yellow
                    // button was dead (toolkit audit #2).
                    match data[0] {
                        3 => wm.set_minimised(e.window, true),  // IconicState
                        1 => { wm.set_minimised(e.window, false); wm.focus(e.window); }
                        _ => {}
                    }
                } else if e.type_ == wm.atoms.net_close_window {
                    if wm.clients.contains_key(&e.window) {
                        wm.close_client(e.window);
                    }
                } else if e.type_ == wm.atoms.net_request_frame_extents {
                    let tb = match wm.clients.get(&e.window) {
                        Some(c) => wm.tb_for(c),
                        None if wm.window_csd(e.window) => 0,
                        None => wm.titlebar(),
                    };
                    let _ = wm.conn.change_property32(PropMode::REPLACE, e.window,
                        wm.atoms.net_frame_extents, AtomEnum::CARDINAL,
                        &[0, 0, tb.max(0) as u32, 0]);
                } else if e.type_ == wm.atoms.net_wm_moveresize {
                    // _NET_WM_MOVERESIZE (CSD headerbar drag /
                    // edge resize, Qt frameless): data = x_root,
                    // y_root, direction, button, source. The
                    // client has ungrabbed; we take the pointer
                    // grab and run the SAME drag a titlebar
                    // press runs (motion coalescing, clamps,
                    // un-maximise-on-drag included).
                    let (rx, ry, dir) = (data[0] as i32, data[1] as i32, data[2]);
                    if dir == 11 {
                        wm.drag = Drag::None;
                        let _ = wm.conn.ungrab_pointer(Time::CURRENT_TIME);
                    } else if let Some(c) = wm.clients.get(&e.window).cloned() {
                        let zone = match dir {
                            0 => Some(Zone::NW), 1 => Some(Zone::N),
                            2 => Some(Zone::NE), 3 => Some(Zone::E),
                            4 => Some(Zone::SE), 5 => Some(Zone::S),
                            6 => Some(Zone::SW), 7 => Some(Zone::W),
                            _ => None, // 8 move; 9/10 keyboard: not offered
                        };
                        let started = if dir == 8 && !c.fullscreen {
                            wm.drag = Drag::Move { win: e.window,
                                dx: rx - c.x, dy: ry - c.y,
                                was_max: c.maximised, start_x: rx };
                            true
                        } else if let Some(z) = zone {
                            if c.maximised || c.fullscreen { false } else {
                                wm.drag = Drag::Resize { win: e.window, zone: z,
                                    sx: rx, sy: ry, geo: (c.x, c.y, c.w, c.h) };
                                true
                            }
                        } else { false };
                        if started {
                            wm.focus(e.window);
                            let _ = wm.conn.grab_pointer(false, wm.root,
                                EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE
                                    | EventMask::POINTER_MOTION,
                                GrabMode::ASYNC, GrabMode::ASYNC,
                                0u32, 0u32, Time::CURRENT_TIME);
                            println!("WM_MOVERESIZE win={:#x} dir={} at=({}, {})", e.window, dir, rx, ry);
                        }
                    }
                } else if e.type_ == wm.atoms.net_current_desktop {
                    wm.switch_desktop(data[0]);
                } else if e.type_ == wm.atoms.net_wm_desktop {
                    wm.move_to_desktop(e.window, data[0]);
                } else if e.type_ == wm.atoms.net_moveresize_window {
                    // v0.0.225: same WM-owned geometry guard
                    // as ConfigureRequest (see above).
                    if wm.clients.get(&e.window)
                        .map(|c| c.maximised || c.fullscreen).unwrap_or(false)
                    {
                        println!("MOVERESIZE_IGNORED_MAXIMISED win={}", e.window);
                        wm.enforce_maximised_fullscreen(false);
                        wm.layout(e.window);
                    } else if let Some(mut c) = wm.clients.get(&e.window).cloned() {
                        if std::env::var("MARKHOR_WM_DEBUG").is_ok() {
                            println!("NET_MOVERESIZE_WINDOW win={:#x} flags={:#x} x={} y={} w={} h={} cur={},{} csd={}",
                                e.window, data[0], data[1] as i32, data[2] as i32, data[3], data[4], c.x, c.y, c.csd);
                        }
                        let flags = data[0];
                        if flags & (1 << 8) != 0 {
                            c.x = data[1] as i32;
                        }
                        if flags & (1 << 9) != 0 {
                            // Same gravity rule as ConfigureRequest.
                            c.y = data[2] as i32 + wm.tb_for(&c);
                        }
                        let rw = if flags & (1 << 10) != 0 { data[3] as i64 } else { c.w as i64 };
                        let rh = if flags & (1 << 11) != 0 { data[4] as i64 } else { c.h as i64 };
                        (c.w, c.h) = wm.clamp_for(&c, rw, rh);
                        wm.clients.insert(e.window, c);
                        wm.layout(e.window);
                    }
                }
            }
            Event::ButtonPress(e) => {
                if std::env::var("MARKHOR_WM_DEBUG").is_ok() {
                    markhor_core::log("markhor-wm", &format!("PRESS event={:#x} child={:#x} root=({}, {}) ev=({}, {})", e.event, e.child, e.root_x, e.root_y, e.event_x, e.event_y));
                }
                if wm.force_quit_dialog.as_ref().map(|d| d.0) == Some(e.event) {
                    let (x, y) = (e.event_x as i32, e.event_y as i32);
                    let target = wm.force_quit_dialog.as_ref().map(|d| d.1);
                    if (132..168).contains(&y) && (236..356).contains(&x) {
                        if let Some(t) = target {
                            println!("FORCE_QUIT win={:#x}", t);
                            let _ = wm.conn.kill_client(t);
                            wm.close_refused.remove(&t);
                            if wm.pending_close.map(|pc| pc.win) == Some(t) {
                                wm.pending_close = None;
                            }
                        }
                        wm.close_force_quit_dialog();
                    } else if (132..168).contains(&y) && (84..204).contains(&x) {
                        // Wait: fresh start — the next close is
                        // a first attempt again (ping timeout
                        // re-arms if it stays hung).
                        if let Some(t) = target {
                            wm.close_refused.remove(&t);
                        }
                        wm.close_force_quit_dialog();
                    }
                } else if Some(e.event) == wm.confirm_logout {
                    let (x, y) = (e.event_x as i32, e.event_y as i32);
                    if (122..158).contains(&y) && (216..336).contains(&x) {
                        wm.close_confirm_logout();
                        let _ = markhor_ipc::call("session", &serde_json::json!({"cmd": "logout", "confirmed": true}));
                    } else if (122..158).contains(&y) && (64..184).contains(&x) {
                        wm.close_confirm_logout();
                    }
                } else if wm.mc.as_ref().map(|m| m.win) == Some(e.event) {
                    // Item N6 press routing: × badges and the "+"
                    // pill act immediately; a Space pill switches
                    // (and exits); a tile press is PENDING — the
                    // release decides click (activate + exit) vs
                    // drag (move to a Space); a press anywhere
                    // else dismisses MC.
                    let (x, y) = (e.event_x as i32, e.event_y as i32);
                    let (tiles, pills, add_pill, hover_tile, hover_pill) = match &wm.mc {
                        Some(mc) => (mc.tiles.clone(), mc.pills.clone(), mc.add_pill, mc.hover_tile, mc.hover_pill),
                        None => (Vec::new(), Vec::new(), None, None, None),
                    };
                    let in_rect = |r: (i32, i32, i32, i32)| x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3;
                    if let Some(ap) = add_pill {
                        if in_rect(ap) {
                            wm.add_desktop();
                            wm.draw_mission_control();
                            continue;
                        }
                    }
                    let pill_hit = pills.iter().find(|p| in_rect((p.0, p.1, p.2, p.3))).copied();
                    if let Some((px, py, pw, _ph, d)) = pill_hit {
                        let badge = (px + pw - 12, py - 6, 18, 18);
                        let empty = !wm.clients.values().any(|c| c.desktop == d);
                        if hover_pill == Some(d) && d != wm.current_desktop && empty && in_rect(badge) {
                            wm.remove_desktop(d);
                            wm.draw_mission_control();
                        } else {
                            wm.close_mission_control();
                            wm.switch_desktop(d);
                        }
                        continue;
                    }
                    let tile_hit = tiles.iter().find(|t| in_rect((t.0, t.1, t.2, t.3))).copied();
                    if let Some((tx, ty, _tw, _th, win)) = tile_hit {
                        let badge = (tx - 1, ty - 1, 22, 22);
                        if hover_tile == Some(win) && in_rect(badge) {
                            wm.close_client(win);
                            if let Some(mc) = &mut wm.mc {
                                mc.closed.insert(win);
                                mc.hover_tile = None;
                            }
                            println!("MC_CLOSE_WIN win={:#x}", win);
                            markhor_core::log("markhor-wm", &format!("MC_CLOSE_WIN win={:#x}", win));
                            wm.draw_mission_control();
                        } else if let Some(mc) = &mut wm.mc {
                            mc.press = Some((win, x, y, x - tx, y - ty));
                        }
                        continue;
                    }
                    wm.close_mission_control();
                } else if (e.event == wm.root || e.event == wm.desktop_win) && e.detail == 1 {
                    // Clicking the desktop takes keyboard focus
                    // (it used to do nothing, so focus could stay
                    // None and every shortcut stayed dead).
                    wm.focus_desktop("desktop-click");
                    // S2-030: icon select / double-click open / drag start.
                    let (x, y) = (e.root_x as i32, e.root_y as i32);
                    let hit = wm.desktop_icons.iter().find(|i| x >= i.0 && x < i.0 + i.2 && y >= i.1 && y < i.1 + i.3).cloned();
                    match hit {
                        Some((ix, iy, _, _, path)) => {
                            let now = now_ms();
                            let (lt, lx, ly) = wm.last_click;
                            if wm.desktop_icon_sel.as_ref() == Some(&path)
                                && now - lt < wm.theme.metrics.double_click_ms as u64
                                && (x - lx).abs() < 6 && (y - ly).abs() < 6 {
                                wm.last_click = (0, 0, 0);
                                wm.open_desktop_item(&path);
                            } else {
                                wm.last_click = (now, x, y);
                                wm.desktop_icon_sel = Some(path.clone());
                                wm.desktop_drag = Some((path, x - ix, y - iy, false));
                                wm.draw_desktop_icons(true);
                            }
                        }
                        None => { wm.desktop_icon_sel = None; wm.draw_desktop_icons(true); }
                    }
                } else if (e.event == wm.root || e.event == wm.desktop_win) && e.detail == 3 {
                    // Item I1: right-click on the desktop itself
                    // (the desktop drop window covers it since
                    // v0.0.32; root kept for safety).
                    wm.open_desktop_menu(e.root_x as i32, e.root_y as i32);
                } else if let Some(&(win, zone)) = wm.grip_of.get(&e.event) {
                    // v0.0.15: press in the extreme rounded corner
                    // triangle (comp-off grip). Start the same
                    // resize drag a frame/client corner press
                    // starts; motion/release flow through the
                    // shared handlers.
                    if e.detail == 1 {
                        // Set the drag BEFORE focus: focus
                        // restacks/refreshes grips, and
                        // sync_grips' dragging guard is what
                        // stops it unmapping the pressed grip
                        // (which would kill the implicit grab
                        // established by this very press).
                        if let Some(c) = wm.clients.get(&win).cloned() {
                            if !c.maximised && !c.fullscreen {
                                wm.drag = Drag::Resize {
                                    win,
                                    zone,
                                    sx: e.root_x as i32,
                                    sy: e.root_y as i32,
                                    geo: (c.x, c.y, c.w, c.h),
                                };
                                println!(
                                    "GRIP_RESIZE_START win={:#x} zone={:?} root=({}, {}) geo={}x{}+{}+{}",
                                    win, zone, e.root_x, e.root_y, c.w, c.h, c.x, c.y
                                );
                                markhor_core::log(
                                    "markhor-wm",
                                    &format!("GRIP_RESIZE_START win={:#x} zone={:?}", win, zone),
                                );
                            }
                        }
                        wm.focus(win);
                    }
                } else if let Some(&win) = wm.frame_of.get(&e.event) {
                    let _ = win;
                    // [dock-flicker 2026-12-19, minimal WM guard]
                    // Frame gestures are left-button only: a wheel
                    // tick (4-7) on the titlebar used to focus +
                    // start a move drag, and on a traffic light it
                    // closed/minimised the window.
                    if e.detail == 1 {
                        wm.handle_button_press(e.event, e.root_x as i32, e.root_y as i32, e.event_x as i32, e.event_y as i32, u16::from(e.state) & wm.mod_masks.0 != 0);
                    }
                } else if wm.clients.contains_key(&e.event) {
                    // Client press, frozen by the passive SYNC grab.
                    // Edge/corner presses become WM resize drags
                    // (pointer thawed to ASYNC for the WM); every
                    // other press is REPLAYED to the application,
                    // which then receives the whole gesture normally.
                    let c = wm.clients.get(&e.event).cloned();
                    let mut kept = false;
                    if let Some(c) = c {
                        let z = wm.client_zone(&c, e.event_x as i32, e.event_y as i32);
                        // [dock-flicker 2026-12-19] resize is a
                        // left drag; a wheel tick at a window edge
                        // was swallowed as a resize start.
                        if e.detail == 1 && z != Zone::Client && !c.maximised && !c.fullscreen {
                            let name = wm.zone_cursor(z);
                            let size = wm.theme.theme.cursor_size;
                            wm.cursors.apply(&wm.conn, c.frame, name, size as u32, &wm.atoms);
                            wm.cursors.apply(&wm.conn, e.event, name, size as u32, &wm.atoms);
                            wm.drag = Drag::Resize {
                                win: e.event,
                                zone: z,
                                sx: e.root_x as i32,
                                sy: e.root_y as i32,
                                geo: (c.x, c.y, c.w, c.h),
                            };
                            kept = true;
                        }
                    }
                    if kept {
                        let _ = wm.conn.allow_events(Allow::ASYNC_POINTER, Time::CURRENT_TIME);
                    } else {
                        let _ = wm.conn.allow_events(Allow::REPLAY_POINTER, Time::CURRENT_TIME);
                    }
                    // [dock-flicker 2026-12-19, minimal WM guard]
                    // Click-to-focus is for real buttons (1-3)
                    // only. Wheel ticks (4-7) and back/forward
                    // (8/9) are ButtonPress too, and focus() here
                    // ran per scroll tick: it raises the frame to
                    // the very top (above the Dock), redraws every
                    // frame, republishes _NET_CLIENT_LIST (the
                    // Dock rebuilt + repainted), and only then
                    // re-raises ABOVE windows — the owner's
                    // "Dock flickers while scrolling" on 2-core
                    // QEMU (measured: 60 Dock draws and the client
                    // frame above the Dock in 16/595 stacking
                    // samples for 40 ticks; scripts/
                    // dock-scroll-toggle-proof.py). Scrolling an
                    // inactive window also no longer steals focus,
                    // as on macOS.
                    if e.detail <= 3 {
                        wm.focus(e.event);
                    }
                }
            }
            Event::MotionNotify(e) => {
                if std::env::var("MARKHOR_WM_DEBUG").is_ok() {
                    markhor_core::log("markhor-wm", &format!("MOTION event={:#x} root=({}, {}) drag={}", e.event, e.root_x, e.root_y, if matches!(wm.drag, Drag::None) { "none" } else { "active" }));
                }
                if e.event == wm.desktop_win && wm.desktop_drag.is_some() {
                    let (x, y) = (e.root_x as i32, e.root_y as i32);
                    if let Some((path, dx, dy, _)) = wm.desktop_drag.clone() {
                        wm.desktop_drag = Some((path.clone(), dx, dy, true));
                        wm.desktop_drag_pos = Some((x - dx, y - dy));
                        wm.draw_desktop_icons(true);
                    }
                } else if wm.mc.as_ref().map(|m| m.win) == Some(e.event) {
                    // Item N6: Mission Deck hover + thumbnail
                    // drag tracking. A pending press becomes a
                    // drag past a 6 px threshold; hover changes
                    // and drag moves repaint MC.
                    let (x, y) = (e.event_x as i32, e.event_y as i32);
                    let mut changed = false;
                    if let Some(mc) = &mut wm.mc {
                        let ht = mc.tiles.iter().find(|t| x >= t.0 && x < t.0 + t.2 && y >= t.1 && y < t.1 + t.3).map(|t| t.4);
                        let hp = mc.pills.iter().find(|p| x >= p.0 && x < p.0 + p.2 && y >= p.1 && y < p.1 + p.3).map(|p| p.4);
                        if ht != mc.hover_tile || hp != mc.hover_pill {
                            mc.hover_tile = ht;
                            mc.hover_pill = hp;
                            changed = true;
                        }
                        if mc.drag.is_none() {
                            if let Some((w, sx, sy, ox, oy)) = mc.press {
                                if (x - sx).abs() + (y - sy).abs() > 6 {
                                    mc.drag = Some((w, ox, oy, x, y));
                                    changed = true;
                                }
                            }
                        }
                        if let Some(d) = &mut mc.drag {
                            if d.3 != x || d.4 != y {
                                d.3 = x;
                                d.4 = y;
                                changed = true;
                            }
                        }
                    }
                    if changed {
                        wm.draw_mission_control();
                    }
                } else if !matches!(wm.drag, Drag::None) {
                    // v0.0.28 coalesce: drain queued motion events
                    // and apply only the latest position — RDP
                    // delivers motion in bursts and every applied
                    // step costs a window move + client repaint.
                    let (mut mx, mut my) = (e.root_x as i32, e.root_y as i32);
                    loop {
                        match wm.conn.poll_for_event() {
                            Ok(Some(Event::MotionNotify(m))) => {
                                mx = m.root_x as i32;
                                my = m.root_y as i32;
                            }
                            Ok(Some(other)) => {
                                wm.pending_event = Some(other);
                                break;
                            }
                            _ => break,
                        }
                    }
                    // v0.0.36: in the reduced profile apply at
                    // most once per remote-frame interval,
                    // coalescing to the latest position (the
                    // loop-top take_due / button release apply
                    // the parked final position). Full profile
                    // applies every motion, unchanged.
                    let reduced = wm.reduced();
                    let interval = wm.theme.metrics.frame_interval_ms(true);
                    if let Some((mx, my)) = wm
                        .drag_pacer
                        .offer((mx, my), std::time::Instant::now(), reduced, interval)
                    {
                        wm.handle_motion(mx, my);
                    }
                } else {
                    // Hover: publish the contextual cursor for the
                    // zone under the pointer (frame titlebar/edges,
                    // client edges), changing it only on transitions.
                    let zone = if let Some(&(_, zone)) = wm.grip_of.get(&e.event) {
                        Some(zone)
                    } else if let Some(&win) = wm.frame_of.get(&e.event) {
                        wm.clients.get(&win).map(|c| {
                            let fy = e.event_y as i32;
                            let fx = e.event_x as i32;
                            // Frame coords: reuse zone_at with a
                            // synthetic client-relative conversion —
                            // zone_at expects frame coords already.
                            let _ = (fx, fy);
                            wm.zone_at(c, fx, fy)
                        })
                    } else if let Some(c) = wm.clients.get(&e.event) {
                        Some(wm.client_zone(c, e.event_x as i32, e.event_y as i32))
                    } else {
                        None
                    };
                    if let Some(z) = zone {
                        let name = wm.zone_cursor(z);
                        if wm.hover_cursor != Some((e.event, name)) {
                            wm.hover_cursor = Some((e.event, name));
                            let size = wm.theme.theme.cursor_size;
                            wm.cursors.apply(&wm.conn, e.event, name, size as u32, &wm.atoms);
                        }
                    }
                    // v0.0.19 traffic-light glyphs: hovering any of
                    // close/min/max arms the cluster; motion anywhere
                    // else (titlebar, client, another frame) disarms
                    // it. Redraw only on transitions.
                    let new_hover = match wm.frame_of.get(&e.event) {
                        Some(&win) => wm
                            .clients
                            .get(&win)
                            .and_then(|c| wm.traffic_hit(c, e.event_x as i32, e.event_y as i32))
                            .map(|_| win),
                        None => None,
                    };
                    if new_hover != wm.traffic_hover {
                        let old = std::mem::replace(&mut wm.traffic_hover, new_hover);
                        if let Some(w) = old {
                            if Some(w) != new_hover {
                                wm.draw_frame(w);
                            }
                        }
                        if let Some(w) = new_hover {
                            wm.draw_frame(w);
                        }
                        let _ = wm.conn.flush();
                    }
                }
            }
            Event::LeaveNotify(e) => {
                // Pointer left a frame entirely (or into its client):
                // the traffic cluster returns to plain dots even
                // without a further motion event.
                if let Some(&win) = wm.frame_of.get(&e.event) {
                    if wm.traffic_hover == Some(win) {
                        wm.traffic_hover = None;
                        wm.draw_frame(win);
                        let _ = wm.conn.flush();
                    }
                }
            }
            Event::ButtonRelease(e) => {
                if e.event == wm.desktop_win {
                    // R7: persist the icon position once, here.
                    if let (Some((path, _, _, true)), Some(pos_xy)) =
                        (wm.desktop_drag.take(), wm.desktop_drag_pos.take())
                    {
                        if let Some(name) = path.file_name().map(|n| n.to_string_lossy().to_string()) {
                            let mut pos = Wm::desktop_icon_positions();
                            pos.insert(name, pos_xy);
                            let _ = std::fs::write(markhor_core::config_file("desktop-icons.json"),
                                serde_json::to_string(&pos).unwrap_or_default());
                            println!("DESKTOP_ICON_MOVED path={} pos={:?}", path.to_string_lossy(), pos_xy);
                        }
                    } else {
                        wm.desktop_drag = None;
                        wm.desktop_drag_pos = None;
                    }
                }
                if wm.mc.as_ref().map(|m| m.win) == Some(e.event) {
                    // Item N6 release routing: a drag ending over
                    // a Space pill moves the window there (MC
                    // stays open); a drag ending elsewhere just
                    // drops the thumbnail back; a plain click
                    // (press, no drag) activates + exits.
                    let (x, y) = (e.event_x as i32, e.event_y as i32);
                    let (drag, press, pills) = match &wm.mc {
                        Some(mc) => (mc.drag, mc.press, mc.pills.clone()),
                        None => (None, None, Vec::new()),
                    };
                    if let Some(mc) = &mut wm.mc {
                        mc.drag = None;
                        mc.press = None;
                    }
                    if let Some((w, _, _, _, _)) = drag {
                        let target = pills
                            .iter()
                            .find(|p| x >= p.0 && x < p.0 + p.2 && y >= p.1 && y < p.1 + p.3)
                            .map(|p| p.4);
                        if let Some(d) = target {
                            if wm.clients.get(&w).map(|c| c.desktop) != Some(d) {
                                wm.move_to_desktop(w, d);
                                println!("MC_MOVED win={:#x} space={}", w, d + 1);
                                markhor_core::log("markhor-wm", &format!("MC_MOVED win={:#x} space={}", w, d + 1));
                            }
                        }
                        wm.draw_mission_control();
                    } else if let Some((w, _, _, _, _)) = press {
                        wm.close_mission_control();
                        if let Some(d) = wm.clients.get(&w).map(|c| c.desktop) { wm.switch_desktop(d); }
                        wm.focus(w);
                    }
                } else {
                    let dragged = match &wm.drag {
                        Drag::Move { win, .. } => Some(*win),
                        Drag::Resize { win, .. } => Some(*win),
                        Drag::None => None,
                    };
                    let move_drag = matches!(wm.drag, Drag::Move { .. });
                    // v0.0.36: a paced (pending) drag position
                    // must land at the release point, not be
                    // dropped with the drag.
                    if dragged.is_some() {
                        if let Some((mx, my)) =
                            wm.drag_pacer.take_final((e.root_x as i32, e.root_y as i32))
                        {
                            wm.handle_motion(mx, my);
                        }
                    } else {
                        wm.drag_pacer.reset();
                    }
                    wm.drag = Drag::None;
                    // Ends a _NET_WM_MOVERESIZE grab; a no-op
                    // for ordinary implicit-grab drags.
                    let _ = wm.conn.ungrab_pointer(Time::CURRENT_TIME);
                    if let Some(w) = dragged {
                        // Batch 3: drag-to-top maximise — a
                        // titlebar drag released at the work-area
                        // top edge maximises (Finder/Windows
                        // snap-to-top). Not from maximised/
                        // fullscreen (that drag un-maximises).
                        let can = wm.clients.get(&w)
                            .map(|c| !c.maximised && !c.fullscreen && !c.csd)
                            .unwrap_or(false);
                        let zone = if move_drag && can {
                            wmcore::drag_tile_zone(e.root_x as i32, e.root_y as i32, wm.workarea())
                        } else { None };
                        wm.update_tile_preview(None, w);
                        if zone == Some("maximise") {
                            println!("WM_DRAG_TOP_MAXIMISE win={:#x}", w);
                            wm.set_maximised(w, true);
                        } else if let Some(side) = zone {
                            // R265 drag-to-edge tile.
                            println!("WM_DRAG_TILE win={:#x} side={}", w, side);
                            wm.apply_tile(w, side);
                        } else {
                            // Final geometry: full layout once on
                            // release (v0.0.28 drag fast path skipped
                            // frame redraw/shapes/grips per motion).
                            wm.layout(w);
                        }
                    }
                }
            }
            Event::SelectionNotify(e) => {
                if e.selection == wm.xdnd.selection && e.requestor == wm.desktop_win {
                    wm.handle_desktop_selection(&e);
                }
            }
            Event::Expose(e) => {
                if wm.mc.as_ref().map(|m| m.win) == Some(e.window) && e.count == 0 {
                    // Map expose: scene diff (nothing new).
                    // Later expose (uncover): force full present.
                    if let Some(mc) = &mut wm.mc {
                        if mc.exposes > 0 {
                            mc.scene.invalidate_present();
                        }
                        mc.exposes += 1;
                    }
                    wm.draw_mission_control();
                } else if e.window == wm.desktop_win && e.count == 0 {
                    wm.draw_desktop_icons(true);
                } else if Some(e.window) == wm.confirm_logout && e.count == 0 {
                    wm.draw_confirm_logout();
                } else if wm.force_quit_dialog.as_ref().map(|d| d.0) == Some(e.window) && e.count == 0 {
                    wm.draw_force_quit_dialog();
                } else if let Some(&win) = wm.frame_of.get(&e.window) {
                    // Mid-animation the tick draws the frame at
                    // the step rect; an expose redraw at stored
                    // (final) geometry painted a stepped titlebar.
                    if e.count == 0 && wm.anim.as_ref().map(|a| a.win) != Some(win) {
                        wm.draw_frame_forced(win);
                    }
                }
            }
            Event::PropertyNotify(e) => {
                if e.window == wm.desktop_win && e.state == Property::NEW_VALUE
                    && wm.desktop_pending.as_ref().map(|p| p.incr.is_some() && p.prop == e.atom).unwrap_or(false)
                {
                    wm.handle_desktop_incr_chunk(e.atom);
                } else if wm.clients.contains_key(&e.window)
                    && e.atom == wm.atoms.motif_wm_hints
                {
                    // Late CSD declaration (2026-12-30 owner
                    // (18) "top boxes clutter"): some GTK apps
                    // set _MOTIF_WM_HINTS decorations=none
                    // AFTER map; framed with a WM titlebar by
                    // then, they showed WM strip + headerbar
                    // stacked. Adopt CSD live: drop the strip,
                    // keep the visible top edge where it was.
                    let now_csd = wm.window_csd(e.window);
                    let was = wm.clients.get(&e.window).map(|c| c.csd).unwrap_or(false);
                    if now_csd && !was {
                        let tb = wm.titlebar();
                        let ext = wm.window_gtk_extents(e.window);
                        if let Some(c) = wm.clients.get_mut(&e.window) {
                            c.csd = true;
                            c.gtk_extents = ext;
                            c.y -= tb;
                            c.h += tb as u32;
                        }
                        println!("WM_CSD_LATE win={:#x} titlebar strip dropped", e.window);
                        markhor_core::log("markhor-wm",
                            &format!("WM_CSD_LATE win={:#x}", e.window));
                        wm.layout(e.window);
                        if let Some(comp) = &mut wm.comp {
                            comp.request_full();
                        }
                    }
                } else if wm.clients.contains_key(&e.window)
                    && (e.atom == wm.atoms.net_wm_name || e.atom == u32::from(AtomEnum::WM_NAME))
                {
                    let title = markhor_x11::window_title(&wm.conn, e.window, &wm.atoms);
                    if let Some(c) = wm.clients.get_mut(&e.window) {
                        c.title = title;
                    }
                    wm.draw_frame(e.window);
                }
            }
            Event::Error(e) => {
                if std::env::var("MARKHOR_WM_DEBUG").is_ok() {
                    markhor_core::log("markhor-wm", &format!("X_ERROR code={} major={} minor={} bad={:#x}", e.error_code, e.major_opcode, e.minor_opcode, e.bad_value));
                }
            }
            _ => {}
        }
        // If more events are already queued, handle them before
        // painting: the paint is the expensive part and the queue
        // may contain a MapRequest that matters more. EXCEPT while
        // an animation runs: every animation tick generates
        // ConfigureNotify events, so the queue never drained and
        // the overlay froze for the whole animation (the genie
        // mid-flight capture showed the first tick's frame, then
        // nothing until the animation ended — and the minimised
        // window's ghost lingered after it). During animations,
        // paint first; the stashed event is handled next pass.
        if wm.pending_event.is_none() {
            if let Ok(Some(e)) = wm.conn.poll_for_event() {
                wm.pending_event = Some(e);
                let _ = wm.conn.flush();
                if wm.anim.is_none() {
                    continue;
                }
            }
        }
        // v0.0.41: also draw one settled frame after the
        // entrance completes (prev_alpha < 1) so the final
        // fade step is presented by the entrance, not charged
        // to the first hover.
        if wm.mc.as_ref().map(|s| !s.entrance.done() || s.prev_alpha < 1.0).unwrap_or(false)
            && wm.theme.metrics.animations_on()
            && wm.last_mc_draw.elapsed()
                >= std::time::Duration::from_millis(
                    wm.frame_interval(),
                )
        {
            wm.last_mc_draw = std::time::Instant::now();
            wm.draw_mission_control();
        }
        // Live tiles: re-capture window thumbnails once a
        // second while the Deck is open (frame backing
        // pixmaps stay readable under the MC window), so a
        // playing video / clock is not a frozen snapshot.
        if wm.mc.as_ref().map(|mc| mc.thumbs_at.elapsed() >= std::time::Duration::from_millis(1000)).unwrap_or(false) {
            let wins: Vec<Window> = wm.stacking.clone();
            let mut fresh = std::collections::HashMap::new();
            for w in &wins {
                if let Some(c) = wm.clients.get(w) {
                    if !c.minimised && !c.background {
                        let fh = c.h + wm.tb_for(c) as u32;
                        if let Some(mut t) = markhor_render::capture_window(&wm.conn, c.frame, c.w, fh) {
                            if let Ok(mut d) = t.data() { for px in d.chunks_exact_mut(4) { px[3] = 255; } }
                            fresh.insert(*w, t);
                        }
                    }
                }
            }
            if let Some(mc) = &mut wm.mc {
                mc.thumbs = fresh;
                mc.thumb_gen = mc.thumb_gen.wrapping_add(1);
                mc.thumbs_at = std::time::Instant::now();
            }
            wm.draw_mission_control();
        }
        wm.paint_compositor();
        let _ = wm.conn.flush();
    }
}

#[cfg(test)]
mod mc_tests {
    use super::{mc_space_card, mc_spatial_step};

    #[test]
    fn space_cards_fit_and_shrink() {
        let (w, h) = mc_space_card(4, 1280);
        assert!(w >= 100 && w <= 148 && h > w / 2);
        assert!(4 * w + 44 + 40 <= 1280);
        let (w16, _) = mc_space_card(16, 1280);
        assert!(16 * w16 + 44 + 160 <= 1280 + 16 * 56, "w16={}", w16);
        let (w_small, _) = mc_space_card(4, 640);
        assert!(w_small < w);
    }

    #[test]
    fn spatial_step_picks_nearest_in_direction() {
        // 2x2 grid: 1 2 / 3 4
        let tiles = vec![
            (0, 0, 100, 80, 1u32), (120, 0, 100, 80, 2),
            (0, 100, 100, 80, 3), (120, 100, 100, 80, 4),
        ];
        assert_eq!(mc_spatial_step(&tiles, 1, 1, 0), Some(2));
        assert_eq!(mc_spatial_step(&tiles, 1, 0, 1), Some(3));
        assert_eq!(mc_spatial_step(&tiles, 4, -1, 0), Some(3));
        assert_eq!(mc_spatial_step(&tiles, 4, 0, -1), Some(2));
        assert_eq!(mc_spatial_step(&tiles, 2, 1, 0), None);
        assert_eq!(mc_spatial_step(&tiles, 99, 1, 0), None);
    }
}

#[cfg(test)]
mod first_party_tests {
    use super::first_party;

    #[test]
    fn settings_instance_counts_as_first_party() {
        // Verify 2026-12-23: Settings WM_CLASS is
        // instance=markhor-settings, class=Settings; the
        // class-only check left Ctrl+Q ungrabbed for it.
        assert!(first_party("Settings", "markhor-settings"));
        assert!(first_party("markhor-calculator", "markhor-calculator"));
        assert!(!first_party("Firefox", "firefox"));
        assert!(!first_party("", ""));
    }
}

#[cfg(test)]
mod pacer_tests {
    use super::MotionPacer;
    use std::time::{Duration, Instant};

    #[test]
    fn full_profile_applies_every_motion() {
        let mut p = MotionPacer::default();
        let t0 = Instant::now();
        assert_eq!(p.offer((1, 1), t0, false, 33), Some((1, 1)));
        assert_eq!(p.offer((2, 2), t0 + Duration::from_millis(1), false, 33), Some((2, 2)));
        assert_eq!(p.take_due(t0 + Duration::from_millis(100)), None);
    }

    #[test]
    fn reduced_paces_and_coalesces_to_latest() {
        let mut p = MotionPacer::default();
        let t0 = Instant::now();
        // First motion of a drag applies immediately.
        assert_eq!(p.offer((10, 10), t0, true, 33), Some((10, 10)));
        // Inside the interval: parked, latest wins.
        assert_eq!(p.offer((20, 20), t0 + Duration::from_millis(10), true, 33), None);
        assert_eq!(p.offer((30, 30), t0 + Duration::from_millis(20), true, 33), None);
        assert_eq!(p.take_due(t0 + Duration::from_millis(32)), None);
        assert_eq!(p.take_due(t0 + Duration::from_millis(33)), Some((30, 30)));
        // Next interval measured from the applied pending motion.
        assert_eq!(p.offer((40, 40), t0 + Duration::from_millis(40), true, 33), None);
        assert_eq!(p.take_due(t0 + Duration::from_millis(66)), Some((40, 40)));
    }

    #[test]
    fn release_always_applies_final_position() {
        let mut p = MotionPacer::default();
        let t0 = Instant::now();
        assert_eq!(p.offer((10, 10), t0, true, 33), Some((10, 10)));
        assert_eq!(p.offer((20, 20), t0 + Duration::from_millis(5), true, 33), None);
        // Release before the interval: final (release) position.
        assert_eq!(p.take_final((25, 25)), Some((25, 25)));
        // Pacing reset: next drag's first motion is immediate.
        assert_eq!(p.offer((1, 1), t0 + Duration::from_millis(6), true, 33), Some((1, 1)));
        // Release with nothing pending applies nothing extra.
        assert_eq!(p.take_final((2, 2)), None);
    }
}

#[cfg(test)]
mod frame_title_tests {
    use super::frame_title_geometry;

    #[test]
    fn frame_title_bound_geometry() {
        // 480-wide frame (the About dialog), default
        // cluster_w=76 (traffic_margin 12 + 3*12 + 2*8
        // + spacing_md 12), spacing_md=12: an over-long
        // title ellipsises into the 328 between the
        // symmetric insets, ink in [76, 404] — clear of
        // the lights, which end at 64.
        assert_eq!(frame_title_geometry(480, 600, 76, 12), (76, 328));
        // A title that fits between the insets keeps
        // its old node (text + 2*spacing_md, centred).
        assert_eq!(frame_title_geometry(480, 100, 76, 12), (178, 124));
        // Text exactly filling the inset width inks
        // centred as before; only the node shrinks.
        assert_eq!(frame_title_geometry(480, 328, 76, 12), (76, 328));
        // Larger cluster shrinks the box symmetrically.
        assert_eq!(frame_title_geometry(480, 600, 100, 12), (100, 280));
        // Degenerate narrow frame clamps to a 1px node,
        // still centred.
        assert_eq!(frame_title_geometry(100, 600, 76, 12), (49, 1));
    }

    #[test]
    fn window_button_order_subsets() {
        let mut m = markhor_theme::Metrics::default();
        m.window_controls_order = "close".into();
        assert_eq!(super::window_controls_order(&m), vec![0]);
        // Cluster shrinks with the subset (margin +
        // 1 diameter + 0 gaps + spacing_md = 44 with
        // default metrics, vs 3 buttons + 2 gaps).
        assert_eq!(super::traffic_cluster_w(&m), 44);
        m.window_controls_order = "maximise,close,maximise,bogus".into();
        assert_eq!(super::window_controls_order(&m), vec![2, 0]);
        m.window_controls_order = "".into();
        m.window_controls_side = "right".into();
        assert_eq!(super::window_controls_order(&m), vec![1, 2, 0]);
    }

    #[test]
    fn dock_band_reserve_token_driven() {
        let m = markhor_theme::Metrics::default();
        // v0.0.246 overlay default (owner order): NO band
        // in either auto-hide mode, with or without a
        // dock.toml, whatever the icon/magnification —
        // existing configs without the key get overlay.
        for cfg in [
            serde_json::json!({}),
            serde_json::json!({"autohide": false}),
            serde_json::json!({"autohide": true}),
            serde_json::json!({"reserve_space": false, "icon_size": 64}),
            serde_json::json!({"icon_size": 54, "magnification": true}),
            serde_json::json!({"autohide": true, "magnification": true, "icon_size": 54}),
        ] {
            assert_eq!(super::dock_band_reserve(&m, &cfg), 0, "{cfg}");
        }
        // Explicit reserve_space: the v0.0.153 band, icon
        // 48 + 2*4 padding (§3.5) + 10 dot row + 6 margin
        // + 12 spacing_md = 84. Explicit reserve also wins
        // over auto-hide (the toggle is never dead).
        assert_eq!(super::dock_band_reserve(&m,
            &serde_json::json!({"reserve_space": true})), 84);
        assert_eq!(super::dock_band_reserve(&m,
            &serde_json::json!({"reserve_space": true, "autohide": true})), 84);
        // User icon_size override wins, clamped to tokens.
        assert_eq!(
            super::dock_band_reserve(&m, &serde_json::json!({"reserve_space": true, "icon_size": 64})), 100);
        assert_eq!(
            super::dock_band_reserve(&m, &serde_json::json!({"reserve_space": true, "icon_size": 500})),
            m.dock_max_icon + 2 * m.dock_padding + 10
                + m.dock_bottom_margin + m.spacing_md);
        // v0.0.225 magnification bound: icon 54, mag 0.6
        // (§3.5 1.6x), protrusion 33-7=26 > spacing_md 12,
        // reserve grows by 14: 54+8+10+6+12+14 = 104.
        // Maximised bottom sits at the magnified icon top.
        assert_eq!(
            super::dock_band_reserve(&m, &serde_json::json!(
                {"reserve_space": true, "icon_size": 54, "magnification": true})), 104);
        assert_eq!(
            super::dock_band_reserve(&m, &serde_json::json!(
                {"reserve_space": true, "icon_size": 54, "magnification": false})), 90);
        // Icon 48 magnification: protrusion 29-7=22,
        // excess 10 over the gap.
        assert_eq!(
            super::dock_band_reserve(&m, &serde_json::json!(
                {"reserve_space": true, "magnification": true})), 94);
        // Reserve + auto-hide + magnification: the full
        // bounded band (explicit reserve wins).
        assert_eq!(
            super::dock_band_reserve(&m, &serde_json::json!(
                {"reserve_space": true, "autohide": true, "magnification": true, "icon_size": 54})), 104);
    }

    #[test]
    fn dock_cfg_fingerprint_transitions() {
        // v0.0.225: absent -> created -> same-size rewrite
        // -> deleted are all distinct fingerprints (the
        // first-creation toggle the old is_some guard ate).
        let dir = std::env::temp_dir()
            .join(format!("nx225-fp-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("dock.toml");
        let _ = std::fs::remove_file(&path);
        assert_eq!(super::dock_cfg_fingerprint(&path), None);
        std::fs::write(&path, "autohide = true\n").unwrap();
        let created = super::dock_cfg_fingerprint(&path);
        assert!(created.is_some());
        // Same length, different content (same mtime tick
        // possible): hash must differ.
        std::fs::write(&path, "autohide = fals\n").unwrap();
        let rewritten = super::dock_cfg_fingerprint(&path);
        assert_ne!(created, rewritten);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(super::dock_cfg_fingerprint(&path), None);
        let _ = std::fs::remove_dir(&dir);
    }
}

#[cfg(test)]
mod place_name_tests {
    use super::{ewmh_state_on, motif_no_decorations};
    #[test]
    fn ewmh_state_actions_are_remove_add_toggle() {
        // 0 REMOVE never turns a state on (the GTK4
        // fullscreen blocker), 1 ADD, 2 TOGGLE.
        assert!(!ewmh_state_on(0, false));
        assert!(!ewmh_state_on(0, true));
        assert!(ewmh_state_on(1, false));
        assert!(ewmh_state_on(1, true));
        assert!(ewmh_state_on(2, false));
        assert!(!ewmh_state_on(2, true));
        assert!(ewmh_state_on(9, true));
        assert!(!ewmh_state_on(9, false));
    }

    #[test]
    fn motif_decorations_none_is_csd() {
        assert!(motif_no_decorations(&[2, 0, 0, 0, 0])); // gedit/Firefox
        assert!(motif_no_decorations(&[3, 0, 0, 0, 0]));
        assert!(!motif_no_decorations(&[2, 0, 1, 0, 0])); // all
        assert!(!motif_no_decorations(&[0, 0, 0, 0, 0])); // field meaningless
        assert!(!motif_no_decorations(&[]));
        assert!(!motif_no_decorations(&[2, 0, 0x7e, 0, 0]));
    }

    #[test]
    fn deck_grid_fits_many_windows() {
        for (n, sw, sh) in [(11, 1280, 720), (20, 1280, 720), (6, 1024, 600), (1, 1920, 1080)] {
            let (cols, w, h, gap) = super::deck_grid(n, sw - 48, sh - 130, 30);
            let rows = (n + cols - 1) / cols;
            assert!(cols * w + (cols - 1) * gap <= sw - 48, "n={} width", n);
            assert!(rows * (h + 30) + (rows - 1) * gap <= sh - 130 + 2, "n={} height {}x{} c{} r{}", n, w, h, cols, rows);
        }
    }
    #[test]
    fn mc_badge_small_and_on_thumbnail() {
        // Full tile thumbnail 300x200 at origin.
        let (x, y, size) = super::mc_badge_geom(0.0, 0.0, 300.0, 200.0);
        assert!((24.0..=36.0).contains(&size), "badge {size}");
        assert!(x >= 0.0 && x + size < 300.0);
        // Overlaps the bottom edge, mostly inside.
        assert!(y < 200.0 && y + size > 200.0 && y + size - 200.0 <= 6.0);
        // Small tile: badge shrinks, never oversized.
        let (_, _, small) = super::mc_badge_geom(0.0, 0.0, 120.0, 80.0);
        assert!(small <= 36.0 && small >= 24.0);
    }
    #[test]
    fn mc_icon_key_prefers_first_party_instance() {
        assert_eq!(super::mc_icon_key("settings", "markhor-settings"),
            "markhor-settings");
        assert_eq!(super::mc_icon_key("firefox", "navigator"), "firefox");
        assert_eq!(super::mc_icon_key("", "google-chrome"), "google-chrome");
        assert_eq!(super::mc_icon_key("markhor-notes", "markhor-notes"),
            "markhor-notes");
    }
    #[test]
    fn text20_geometry_grows() {
        assert_eq!(super::titlebar_for_font(28, 11.0), 28);
        assert!(super::titlebar_for_font(28, 20.0) >= 40);
        assert!(super::pill_for_font(20.0).0 > super::pill_for_font(11.0).0 + 50);
        assert!(super::pill_for_font(20.0).1 >= 44);
    }
    #[test]
    fn adopt_hold_matches_only_claimed_backend_pid() {
        // [backend_pid, player_window] claims exactly the
        // window whose _NET_WM_PID is the backend pid.
        assert!(super::adopt_match(&[4242, 0x100], 4242, 0x200));
        assert!(!super::adopt_match(&[4242, 0x100], 9999, 0x200));
        // The player window itself is never held, a zero pid
        // claims nothing, short properties claim nothing.
        assert!(!super::adopt_match(&[4242, 0x100], 4242, 0x100));
        assert!(!super::adopt_match(&[0, 0x100], 0, 0x200));
        assert!(!super::adopt_match(&[4242], 4242, 0x200));
        assert!(!super::adopt_match(&[], 4242, 0x200));
    }
    #[test]
    fn places_are_never_spaces() {
        assert_eq!(super::place_name(0), "Place 1");
        assert_eq!(super::place_name(3), "Place 4");
    }
}
