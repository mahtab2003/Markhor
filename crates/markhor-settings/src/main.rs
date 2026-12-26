// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-settings — System Settings. A sidebar + content window in the
//! macOS System Settings layout. Every control writes the same TOML files
//! the shell reads (theme.toml / metrics.toml / component TOMLs), so a
//! change here is a change everywhere, live. Phase 1 ships Appearance,
//! Keyboard and About; the remaining pages arrive in Phase 2.

use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;

use markhor_theme::{LiveTheme, MotionKind, Rgba, Theme};

type Conn = markhor_x11::Conn;

#[derive(Clone)]
struct Hit {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    action: String,
}

struct Settings {
    conn: Conn,
    win: Window,
    w: i32,
    h: i32,
    theme: LiveTheme,
    icons: markhor_render::IconCache,
    glyphs: markhor_render::GlyphCache,
    page: String,
    /// v0.1.4 stage 2 motion: page fade+rise, modal/panel
    /// fade, switch knob (action, new state, entrance,
    /// content strip), last painted switch states.
    page_anim: Option<markhor_appkit::Entrance>,
    modal_anim: Option<markhor_appkit::Entrance>,
    switch_anim: Option<(String, bool, markhor_appkit::Entrance, i32, i32)>,
    switch_seen: std::collections::HashMap<String, bool>,
    hits: Vec<Hit>,
    sidebar_w: i32,
    drag_divider: Option<i32>,
    status: String,
    /// v0.0.228: raw backend detail behind the friendly
    /// status line (argv/stderr) — secondary only,
    /// surfaced via Copy Status, never painted primary.
    status_detail: String,
    /// v0.0.228 About snapshot, read once per open.
    about_cache: Option<AboutInfo>,
    /// Item N8: the shortcut action currently being rebound
    /// (the next key press is captured as its new binding).
    capture: Option<String>,
    search: String,
    search_c: usize,
    search_all: bool,
    focus_search: bool,
    sidebar_scroll: i32,
    /// v0.0.70 sidebar scrollbar thumb drag:
    /// (grab offset, track_y, track_h, thumb_h, max_off),
    /// plus the last scroll instant for the
    /// scrollbar_visibility=when-scrolling token.
    sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_scroll: std::time::Instant,
    /// v0.0.94 Notifications per-app list scroll (row units)
    /// + its thumb drag, same shape as the sidebar's.
    notif_scroll: i32,
    notif_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_notif_scroll: std::time::Instant,
    /// v0.0.229 Wallpaper page state: preview selection
    /// (None = live spec), scope, current Place, root
    /// size for the exact-aspect preview, pending own
    /// image (registered only on Set), geometry log.
    wp_sel: Option<markhor_theme::wallpaper::Spec>,
    wp_scope_all: bool,
    wp_space: usize,
    wp_root: (i32, i32),
    wp_pending: Option<std::path::PathBuf>,
    wp_log: String,
    /// v0.0.229 open panel (wallpaper own image /
    /// Theme Editor export / import). Cancel writes
    /// nothing anywhere.
    panel: Option<markhor_appkit::OpenPanel>,
    panel_purpose: u8, // 0 wallpaper, 1 te-export, 2 te-import, 3 avatar
    panel_log: String,
    update_status: String,
    update_packages: Vec<String>,
    update_checked: bool,
    storage_cache: Vec<String>,
    menu: markhor_appkit::ContextMenu,
    clip: markhor_appkit::Clipboard,
    /// v0.0.20 Tab focus + cursor cache.
    focused: Option<String>,
    cursors: Option<markhor_x11::CursorTheme>,
    applied_cursor: String,
    /// v0.0.40 retained scene (sidebar header/rows, content
    /// row bands, status, focus overlay).
    scene: markhor_render::scene::Scene,
    /// Content hit rects from the last content-band paint
    /// (refreshed whenever any band repaints; layout cannot
    /// change without a band repainting — page/theme/size/
    /// config changes all repaint bands).
    content_hits: Vec<Hit>,
    /// Per-content-band repaint counters + a whole-content
    /// epoch; band versions hash both.
    band_epochs: Vec<u64>,
    content_epoch: u64,
    prev_snap: Option<Snap>,
    /// Strip (y, h) the in-flight dispatch action may repaint:
    /// a toggle/segmented flip changes its own row (siblings
    /// share the strip), so only bands intersecting it repaint
    /// even though the config fingerprint changed. Cleared when
    /// dispatch returns without drawing.
    pending_dirty: Option<(i32, i32)>,
    /// This frame's sidebar row nodes: (node id, PAGES index,
    /// row cursor y, node bounds y after viewport clipping).
    frame_rows: Vec<(u64, usize, i32, i32)>,
    /// v0.0.152: sidebar glyphs that failed to draw, warned
    /// once each (a missing vendored SVG used to blank the
    /// tile silently — General/Printers/Software Update).
    glyph_warned: std::collections::HashSet<&'static str>,
    /// This frame's sidebar scrollbar geometry (paint node
    /// 12 reads it; the press hit-test recomputes the same
    /// helper so paint and hit-test can never disagree).
    frame_sb: Option<SidebarScrollbar>,
    content_painted: bool,
    /// v0.0.153 content scroll (px): pages taller than
    /// the window (Appearance at the 48 px row pitch
    /// with many icon themes) scroll instead of
    /// clipping their last rows/cards at the fold.
    content_scroll: i32,
    /// Last measured page content height (max hit
    /// bottom + spacing_lg, from the band paint).
    content_h: i32,
    /// v0.0.161: lowest painted content bottom from
    /// wrapped standalone/note lines (they carry no
    /// hit rect, so max-hit-bottom alone would strand
    /// them below the scroll range).
    content_bottom: i32,
    last_content_scroll: std::time::Instant,
    /// v0.0.224 content scrollbar thumb drag, same
    /// shape as the sidebar's. The thumb was painted
    /// since v0.0.153 with drag explicitly deferred —
    /// the owner's main scrollbar defect.
    content_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    /// v0.0.224 server keymap snapshot for modal keys
    /// (refreshed on modal open; RDP layouts).
    keymap: Option<markhor_appkit::Keymap>,
    viewport_log: String,
    layout_log: String,
    /// v0.0.237: longest sidebar page label measured
    /// live in draw() (0 until first frame) + deduped
    /// SETTINGS_SIDEBAR geometry log.
    sidebar_label_w: i32,
    /// Font key sidebar_label_w was measured at (perf
    /// 2026-12-23: re-measuring ~30 labels via pango on
    /// every draw was pure waste; it only moves with the
    /// font family/size).
    sidebar_label_key: (String, i32),
    sidebar_log: String,
    /// v0.0.158 Theme Editor state: selected colour token,
    /// hex/path/name text fields + focus, pre-edit snapshot
    /// of theme.toml+metrics.toml bytes for Revert, and the
    /// in-flight slider drag (action, track x, track w).
    te_selected: String,
    te_hex: String,
    te_hex_c: usize,
    te_name: String,
    te_name_c: usize,
    te_focus: Option<&'static str>,
    te_snapshot: Option<(Option<Vec<u8>>, Option<Vec<u8>>)>,
    te_drag: Option<(String, i32, i32)>,
    /// v0.0.160 last logged settings-lines geometries.
    lines_log: Vec<String>,
    /// v0.0.212 selection modal (owner: multi-value
    /// fields click-cycled / blind-changed with no
    /// preview). Some while the overlay card is up;
    /// its hits and keys take precedence over the
    /// page beneath. Previewing never writes config —
    /// only Apply dispatches the existing write path,
    /// so Cancel leaves every file byte-exact.
    modal: Option<SelectionModal>,
    /// Decoded thumbnail cache (wallpaper rows +
    /// modal preview, cursor glyphs), keyed by
    /// path+size. Surfaces are refcounted clones.
    thumb_cache: std::collections::HashMap<String, Option<cairo::ImageSurface>>,
    /// Dev wallpaper-scroll fix: decoded wallpaper
    /// SOURCES, downscaled once per file (LRU, newest
    /// last; mtime-checked), with the original pixel
    /// size Centre/Tile layout needs. The exact-size
    /// thumb_cache above re-decoded every full-res
    /// gallery image on every size change — harmless
    /// when maximise was instant (0.1.3), but the
    /// 0.1.4 animated open/maximise geometry steps
    /// the client through many sizes, so Settings
    /// froze for tens of seconds on Wallpaper with
    /// wheel/scrollbar events queued behind the
    /// ConfigureNotify draws (measured: 27 s for one
    /// maximise in Xvfb, other pages unaffected).
    wp_sources: Vec<(std::path::PathBuf, Option<std::time::SystemTime>,
                     Option<(i32, i32, cairo::ImageSurface)>)>,
    /// Content-y range of the band being painted, so
    /// the Wallpaper painter can skip surfaces and
    /// labels no band pixel can show (layout and hits
    /// still run whole, so scroll height is exact).
    paint_band: Option<(i32, i32)>,
    /// Icon-theme preview cache: an IconCache built
    /// for the highlighted pack (never the live one),
    /// rebuilt when the highlight changes pack.
    modal_icons: Option<(String, markhor_render::IconCache)>,
    /// v0.0.214 host-system pages: repaint epoch
    /// (host actions / animation / countdown bump it
    /// so content bands repaint), text fields (Wi-Fi
    /// password — never logged, new user name, manual
    /// time), slider drag, pending destructive
    /// confirm, display-mode revert deadline, motion
    /// preview clock, pointer test tracking, and TTL
    /// caches for the slow host lists (wifi/bt/disks/
    /// home usage) so band repaints stay cheap.
    host_epoch: u64,
    wifi_pw: String,
    wifi_pw_c: usize,
    wifi_sel: String,
    new_user: String,
    new_user_c: usize,
    manual_time: String,
    manual_time_c: usize,
    /// v0.0.232 wave-2 fields/state: full-name edit,
    /// hotspot SSID/password, proxy host/port, printer
    /// add name/URI, selected user, Date & Time picker
    /// selection, double-click test tracking.
    full_name: String,
    full_name_c: usize,
    hotspot_ssid: String,
    hotspot_ssid_c: usize,
    hotspot_pw: String,
    hotspot_pw_c: usize,
    proxy_host: String,
    proxy_host_c: usize,
    proxy_port: String,
    proxy_port_c: usize,
    printer_name: String,
    printer_name_c: usize,
    printer_uri: String,
    printer_uri_c: usize,
    login_greeting: String,
    login_greeting_c: usize,
    user_sel: String,
    dt_sel: Option<(i32, u32, u32, u32, u32)>,
    dt_now_cache: (u64, String),
    dbl_last: Option<std::time::Instant>,
    dbl_result: String,
    charge_pending: Option<i32>,
    host_focus: Option<&'static str>,
    host_drag: Option<(String, i32, i32)>,
    confirm_action: Option<String>,
    confirm_seen: Option<String>,
    confirm_label: String,
    disp_confirm: Option<DispConfirm>,
    disp_confirm_secs: i64,
    /// v0.0.231 HostSnap + async dispatch state.
    host_snap: Option<HostSnap>,
    snap_loading: Option<String>,
    snap_tx: std::sync::mpsc::Sender<HostSnap>,
    snap_rx: std::sync::mpsc::Receiver<HostSnap>,
    job_tx: std::sync::mpsc::Sender<HostJobResult>,
    job_rx: std::sync::mpsc::Receiver<HostJobResult>,
    host_busy: Option<String>,
    storage_sel: String,
    disk_label: String,
    disk_label_c: usize,
    luks_pw: String,
    luks_pw_c: usize,
    host_geom_last: std::collections::HashMap<String, (i32, i32)>,
    motion_start: std::time::Instant,
    mouse_test: Option<(i32, i32, i32, i32)>,
    mouse_pos: Option<(i32, i32)>,
    mouse_speed: f64,
    mouse_last: Option<(i32, i32, std::time::Instant)>,
    wifi_cache: Option<(std::time::Instant, Vec<markhor_core::WifiNetwork>)>,
    bt_cache: Option<(std::time::Instant, Vec<markhor_core::BtDevice>)>,
    disks_cache: Option<(std::time::Instant, Vec<DiskRow>)>,
    home_usage_cache: Option<(std::time::Instant, Vec<String>)>,
    sample_cache: std::collections::HashMap<String, String>,
    host_last_tick: std::time::Instant,
}

/// Draw-to-draw state snapshot (v0.0.40): what changed decides
/// which scene nodes repaint. Config files are fingerprinted
/// because page painters read them directly; an external edit
/// repaints the content bands on the next draw, exactly when
/// the old full repaint would have shown it.
#[derive(Clone, PartialEq)]
struct Snap {
    page: String,
    capture: Option<String>,
    update_status: String,
    storage_hash: u64,
    generation: u64,
    config_fp: u64,
    notif_scroll: i32,
    wp_state: String,
    content_scroll: i32,
    te_state: String,
    host_epoch: u64,
    /// v0.0.212: modal open/closed — toggling it
    /// repaints content wholesale so no scrim or
    /// card residue survives the overlay.
    modal_open: bool,
    panel_open: bool,
}

fn config_fingerprint() -> u64 {
    use markhor_render::scene::VersionBuilder;
    let mut v = VersionBuilder::new();
    let mut names: Vec<String> = std::fs::read_dir(markhor_core::config_dir())
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| n.ends_with(".toml") && n != "settings-ui.toml")
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    for name in names {
        v.str(&name);
        // Stat stamp, not contents (perf 2026-12-23: this ran
        // on EVERY draw — animation frames included — reading
        // and hashing every config file each time). Name +
        // length + mtime-nanos catches every real edit; a
        // same-length rewrite inside one mtime tick is the
        // only miss, and the next draw after any other change
        // repaints anyway.
        if let Ok(md) = std::fs::metadata(markhor_core::config_dir().join(&name)) {
            v.u64(md.len());
            let nanos = md.modified().ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0);
            v.u64(nanos);
        }
    }
    v.finish()
}

/// v0.0.226 (audit B): the honest icon-pack list from
/// markhor-render — supplements/aliases (markhor-extra, default,
/// LoginIcons), Hidden themes and cursor-only dirs are not
/// packs and are not offered; every listed pack passed the
/// preview-resolution gate at scan time and carries a detail
/// line saying what it actually re-skins. The currently
/// selected theme is always present (labelled) even if it is
/// a supplement selected before this round, so the modal
/// never shows a selection that is not in the list.
fn installed_icon_themes(current: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = markhor_render::list_icon_themes()
        .into_iter()
        .map(|t| (t.name, t.detail))
        .collect();
    if !current.is_empty() && !out.iter().any(|(n, _)| n == current) {
        out.push((
            current.to_string(),
            "Currently selected — not a full pack".to_string(),
        ));
        out.sort_by(|a, b| a.0.cmp(&b.0));
    }
    out
}

/// Item P4: cursor themes = icon-theme dirs that ship a
/// cursors/ subdir (plus the vendored cursor sets).
fn installed_cursor_themes() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut dirs: Vec<std::path::PathBuf> = vec!["/usr/share/icons".into()];
    if let Ok(home) = std::env::var("HOME") {
        dirs.push(format!("{}/.local/share/icons", home).into());
        dirs.push(format!("{}/.icons", home).into());
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent().and_then(|p| p.parent()).and_then(|p| p.parent()) {
            dirs.push(d.join("assets/cursors"));
            dirs.push(d.join("assets/icons"));
        }
    }
    for dir in &dirs {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                if e.path().join("cursors").is_dir() {
                    let name = e.file_name().to_string_lossy().to_string();
                    if !out.contains(&name) {
                        out.push(name);
                    }
                }
            }
        }
    }
    out.sort();
    out
}

/// Item P4: font families from fontconfig (deduped, sorted).
fn installed_font_families() -> Vec<String> {
    let out = std::process::Command::new("fc-list").arg(":").arg("family").output();
    let mut fams: Vec<String> = Vec::new();
    if let Ok(o) = out {
        for line in String::from_utf8_lossy(&o.stdout).lines() {
            for f in line.split(',') {
                let f = f.trim().to_string();
                if !f.is_empty() && !fams.contains(&f) {
                    fams.push(f);
                }
            }
        }
    }
    fams.sort();
    fams
}

/// Sidebar glyph per page (Lucide, ISC — vendored, THIRD_PARTY.md).
fn page_glyph(id: &str) -> Option<&'static str> {
    Some(match id {
        "appearance" => "lucide:palette",
        "theme-editor" => "lucide:paintbrush",
        "motion" => "lucide:wind",
        "desktop-dock" => "lucide:app-window",
        "panel-items" => "lucide:panel-top",
        "network" => "lucide:wifi",
        "bluetooth" => "lucide:bluetooth",
        "sound" => "lucide:volume-2",
        "displays" => "lucide:monitor",
        "keyboard" => "lucide:keyboard",
        "mouse" => "lucide:mouse",
        "scrolling" => "lucide:move-vertical",
        "battery" => "lucide:battery-medium",
        "privacy" => "lucide:shield",
        "lockscreen" => "lucide:lock",
        "login-screen" => "lucide:eye",
        "notifications" => "lucide:bell",
        "spotlight" => "lucide:search",
        "users" => "lucide:users",
        "about" => "lucide:info",
        "general" => "lucide:settings",
        "wallpaper" => "lucide:image",
        "screen-saver" => "lucide:sparkles",
        "focus" => "lucide:moon",
        "printers" => "lucide:printer",
        "date-time" => "lucide:clock",
        "language" => "lucide:globe",
        "software-update" => "lucide:refresh-cw",
        "storage" => "lucide:hard-drive",
        "accessibility" => "lucide:person-standing",
        "login-items" => "lucide:power",
        "default-apps" => "lucide:layout-grid",
        "control-center" => "lucide:sliders-horizontal",
        _ => return None,
    })
}

const PAGES: &[(&str, &str, &str)] = &[
    // (id, label, tile colour) — macOS System Settings order-ish.
    ("general", "General", "#8e8e93"),
    ("appearance", "Appearance", "#1c1c1e"),
    ("theme-editor", "Theme Editor", "#ff6482"),
    ("wallpaper", "Wallpaper", "#64d2ff"),
    ("screen-saver", "Screen Saver", "#5e5ce6"),
    ("focus", "Focus", "#bf5af2"),
    ("motion", "Motion & Animation", "#ff9f0a"),
    ("desktop-dock", "Desktop & Dock", "#5e5ce6"),
    ("panel-items", "Menu Bar", "#ff9500"),
    ("control-center", "Control Hub", "#0a84ff"),
    ("network", "Network", "#0a84ff"),
    ("bluetooth", "Bluetooth", "#0a84ff"),
    ("sound", "Sound", "#ff453a"),
    ("displays", "Displays", "#64d2ff"),
    ("keyboard", "Keyboard", "#ac8e68"),
    ("mouse", "Mouse & Trackpad", "#30d158"),
    ("scrolling", "Scrolling & Pagination", "#64d2ff"),
    ("battery", "Battery", "#30d158"),
    ("privacy", "Privacy & Security", "#ff9f0a"),
    ("accessibility", "Accessibility", "#0a84ff"),
    ("lockscreen", "Lock Screen", "#ffd60a"),
    ("login-screen", "Login Screen", "#5e5ce6"),
    ("notifications", "Notifications", "#ff453a"),
    ("spotlight", "Moonlight", "#30d158"),
    ("users", "Users", "#bf5af2"),
    ("login-items", "Login Items", "#30d158"),
    ("default-apps", "Default Apps", "#bf5af2"),
    ("printers", "Printers & Scanners", "#8e8e93"),
    ("date-time", "Date & Time", "#ff9f0a"),
    ("language", "Language & Region", "#0a84ff"),
    ("software-update", "Software Update", "#30d158"),
    ("storage", "Storage", "#ac8e68"),
    ("about", "About", "#64d2ff"),
];

/// v0.0.214: settings search keywords per page so
/// searching a control name (wifi, volume, timezone,
/// format, trash…) finds its page, not only the page
/// label. Pure.
fn page_keywords(id: &str) -> &'static str {
    match id {
        "network" => "wifi wi-fi ethernet internet ssid connect password hotspot vpn ip address",
        "bluetooth" => "pair connect headset speaker keyboard mouse device power scan discoverable trust forget battery",
        "sound" => "volume mute speaker output sink headphones audio bell microphone input balance port alert app",
        "displays" => "brightness resolution scaling monitor screen refresh revert rotation arrange mirror primary hz",
        "keyboard" => "layout variant xkb language input repeat delay rate shortcuts hotkeys",
        "mouse" => "pointer speed acceleration trackpad cursor double click test",
        "battery" => "charge health power profile sleep idle suspend upower percent",
        "storage" => "disk partition format mount unmount eject trash cache cleanup space usage drives smart health label rename check resize grow luks encrypted trim",
        "users" => "account add remove password admin avatar login user",
        "date-time" => "timezone time zone clock ntp date 24 hour manual sync",
        "language" => "locale region language format date number lang",
        "printers" => "printer scanner cups default print queue add",
        "motion" => "animation speed reduce motion durations preview frame rate performance",
        "desktop-dock" => "dock magnification opacity transparency bounce animation speed autohide reserve space overlay floating recents running minimise hot corners position desktop widgets widget clock calendar weather reminders up next show hide enable disable cards",
        "lockscreen" => "lock idle sleep saver password wake",
        "login-screen" => "login lock box position avatar picture clock greeting wallpaper logo power card customise customize",
        "screen-saver" => "saver idle sleep lock",
        _ => "",
    }
}

fn page_matches(id: &str, label: &str, q: &str) -> bool {
    q.is_empty() || label.to_lowercase().contains(q) || id.contains(q)
        || page_keywords(id).contains(q)
}

/// v0.0.70 sidebar scrollbar. Audit: the sidebar offset
/// was wheel-only (ButtonPress detail 4/5, +-60, clamped
/// only in draw) with no painted thumb, no thumb drag and
/// no track click — even though Settings itself exposes
/// the scrollbar_visibility / scrollbar_click tokens.
/// Every other list got this in v0.0.65-v0.0.69; the
/// Settings sidebar (27 pages at 30 px pitch under an
/// 80 px header) is next. Pixel units: content height is
/// visible pages x pitch, the viewport is h-84 (the
/// existing draw clamp), the track spans that viewport.
/// One geometry helper shared by painting and the press
/// hit-test, shared appkit scrollbar math.
const SIDEBAR_LIST_TOP: i32 = 80;
/// Font20 audit: the search field grows with text but
/// the list top was fixed at 80, so Search painted
/// over General. List starts below the field, always.
fn sidebar_list_top(m: &markhor_theme::Metrics) -> i32 {
    SIDEBAR_LIST_TOP.max(sidebar_search_y(m) + m.field_height
        + m.spacing_xs + 3)
}
fn sidebar_bubble_h(m: &markhor_theme::Metrics) -> i32 {
    (sidebar_row_pitch(m) - 4).max(20)
}
/// Status band: two wrapped lines at large text
/// instead of one truncated line.
fn status_band_h(m: &markhor_theme::Metrics) -> i32 {
    if m.font_size > 13.0 {
        m.status_band_height.max(
            2 * (m.small_font_size * m.line_height_factor).ceil() as i32
            + m.spacing_sm)
    } else { m.status_band_height }
}
fn sidebar_row_pitch(m: &markhor_theme::Metrics) -> i32 { m.sidebar_row_height }

/// v0.0.237: sidebar width the longest page label
/// needs whole, from the same list_row_layout the
/// rows paint with (icon tile + insets are the row
/// chrome; label_w is measured live in draw()).
/// Pure given the measured label width.
fn sidebar_label_need(m: &markhor_theme::Metrics, label_w: i32) -> i32 {
    let row = markhor_render::list_row_layout(m, 0.0, 0.0, 1000.0, 28.0, true, 20.0);
    label_w.max(0) + (1000.0 - row.text_max_w).ceil() as i32
}

/// v0.0.235 narrow Settings (STATUS v234 gap: below
/// ~640 px the fixed 232 sidebar starved the content
/// column and controls clipped off the card). The
/// effective sidebar preserves the
/// settings_content_min_width token: full preferred
/// width while it fits, then shrinks 1:1 toward
/// settings_sidebar_min_width, then collapses to the
/// icon rail (settings_sidebar_rail_width, labels and
/// search hidden, page icons clickable). The stored
/// preferred width is never overwritten, so widening
/// restores it exactly. v0.0.237 (STATUS v236 gap:
/// sidebar "Motion & Anim…" ellipsised at font_size
/// 17 / 800 wide): the effective width also grows
/// past preferred to the measured longest-label need
/// (sidebar_label_need), capped by the
/// settings_sidebar_max_width token and the same
/// content-minimum budget — at narrow widths the
/// budget still wins and labels ellipsise, then the
/// rail. Returns (effective, rail). Pure; paint,
/// hits, wheel and divider share it.
fn responsive_sidebar_w(w: i32, preferred: i32, label_need: i32,
                        m: &markhor_theme::Metrics) -> (i32, bool) {
    // Content chrome: card inset + grouped inset on
    // both sides (content_column: cw = w - swd - 48
    // at defaults).
    let chrome = 2 * (m.spacing_sm.max(0)
        + m.grouped_card_inset.max(0));
    let budget = w - chrome - m.settings_content_min_width.max(0);
    let want = preferred.max(label_need)
        .min(m.settings_sidebar_max_width.max(preferred));
    if want <= budget {
        (want, false)
    } else if budget >= m.settings_sidebar_min_width {
        (budget, false)
    } else {
        (m.settings_sidebar_rail_width.max(0).min(w.max(0)), true)
    }
}

/// v0.0.160: bounded Settings text (the deferred
/// Settings/Photos sweep; Settings this round).
/// Audit: 10 plain draw_text + 5 draw_text_vcenter
/// sites remained — the sidebar "Settings" title and
/// "No settings found" line, the status line, the
/// heading()/row_label() helpers behind 62 call
/// sites, the Theme Editor group headings, the
/// Keyboard shortcut labels and macOS-defaults
/// notes, the Motion duration label/value columns,
/// the About lines, the placeholder "Nothing here
/// yet." and the About-app footer lines — all
/// painted unbounded, so at larger customised text
/// sizes / narrow widths they ran past the sidebar,
/// the content edge or under their row controls.
/// Measured in the proof font at font_size 17: the
/// longest switch label "Mac-style icons for Linux
/// apps" is 323 (switch column at +300), the longest
/// Theme Editor slider label "Comfortable row
/// height" 255 (track at +180), the longest shortcut
/// label "Screenshot (full screen)" 250 with a
/// "Press a key…" button needing 156 — together
/// wider than the old 256 two-column cell even at
/// the default text size (159 + 128), so the label
/// already painted under its button — and the
/// longest duration label "Mission Deck" 168
/// (value column at +150). Now every line
/// ellipsises into a derived bound, ink at the same
/// origin, and the neighbours yield instead of
/// truncating canonical labels: the switch column,
/// slider track and duration value column shift
/// right for the measured canonical label (uniformly,
/// so columns stay aligned), and the shortcut rows
/// go single-column with the binding button sized
/// to its canonical text. Default geometry is
/// otherwise unchanged (sidebar bound 200 in the 232
/// sidebar, content/status bound cw=520 at 800 wide,
/// switch +300, track +180, duration value +150;
/// only the shortcut rows change at default, where
/// the overlap was already real). v0.0.161: lines
/// wider than the whole content width at
/// font_size 17 (Keyboard notes, About, Position,
/// Markpad/Hot-Corners/Pointer notes, Theme
/// Editor notes) word-wrap into cw instead of
/// ellipsising, rows below shifting by the wrapped
/// extra height (standalone_row / note_line).
struct SettingsLines {
    sidebar_max: f64,
    content_max: f64,
    switch_off: i32,
    switch_label_max: f64,
    slider_track_off: i32,
    slider_label_max: f64,
    shortcut_cols: i32,
    shortcut_col_w: i32,
    shortcut_label_max: f64,
    shortcut_btn_w: i32,
    shortcut_btn_off: i32,
    shortcut_pitch: i32,
    duration_value_off: i32,
    duration_label_max: f64,
    duration_value_max: f64,
    about_footer_max: f64,
}

#[allow(clippy::too_many_arguments)]
fn settings_lines_geometry(content_w: i32, sidebar_w: i32, spacing_sm: i32, spacing_lg: i32,
                           spacing_xl: i32, label_control_gap: i32,
                           switch_label_w: i32, slider_label_w: i32,
                           shortcut_label_w: i32, shortcut_btn_need: i32,
                           duration_label_w: i32, footer_w: i32, font_size: f64,
                           line_height_factor: f64) -> SettingsLines {
    // The caller passes content_column's real width.
    // Re-deriving it here (w - sidebar - 24 - spacing_xl)
    // went stale when grouped_card_inset began growing
    // with text size: at font20 / 640 the bounds thought
    // the column was 362 wide, the painters had 352, and
    // every switch sat 10 px into the card's right inset
    // (found by the desktop-widgets proof). Default text
    // is exact either way (520 at 800x232).
    let cw = content_w.max(0);
    let switch_cap = (cw - 44).max(0);
    let switch_off = 300.max(switch_label_w + label_control_gap).min(switch_cap.max(300.min(switch_cap)));
    // Track keeps >=110px (readout 90): font20 sliders
    // were stubs beside a full-width label column.
    let slider_cap = cw - 200;
    let mut slider_track_off = 180.max(slider_label_w + label_control_gap);
    if slider_cap >= 120 && slider_track_off > slider_cap {
        slider_track_off = slider_cap;
    }
    let shortcut_btn_w = 128.max(shortcut_btn_need);
    let two_col_w = ((cw - 8) / 2).max(0);
    let (shortcut_cols, shortcut_col_w) =
        if shortcut_label_w + label_control_gap + shortcut_btn_w <= two_col_w {
            (2, two_col_w)
        } else {
            (1, cw)
        };
    let shortcut_btn_off = (shortcut_col_w - shortcut_btn_w).max(0);
    let duration_col_w = (cw / 2).max(200);
    let duration_value_off = 150.max(duration_label_w + label_control_gap)
        .min((duration_col_w - 40).max(150.min(duration_col_w)));
    SettingsLines {
        sidebar_max: (sidebar_w - 16 - spacing_lg).max(0) as f64,
        content_max: cw as f64,
        switch_off,
        switch_label_max: (switch_off - label_control_gap).max(0) as f64,
        slider_track_off,
        slider_label_max: (slider_track_off - label_control_gap).max(0) as f64,
        shortcut_cols,
        shortcut_col_w,
        shortcut_label_max: (shortcut_btn_off - label_control_gap).max(0) as f64,
        shortcut_btn_w,
        shortcut_btn_off,
        shortcut_pitch: 30.max((font_size * line_height_factor.max(1.0)).ceil() as i32 + spacing_sm),
        duration_value_off,
        duration_label_max: (duration_value_off - label_control_gap).max(0) as f64,
        duration_value_max: (duration_col_w - duration_value_off).max(0) as f64,
        about_footer_max: (480.max(24 + footer_w + spacing_xl) - 24 - spacing_xl).max(0) as f64,
    }
}

/// v0.0.160: control-column offset for a page whose
/// labels share one column (Keyboard/Mouse/Lock/
/// Screen Saver steppers): the old fixed offset,
/// shifted right when the measured canonical label
/// plus the label_control_gap token needs more, so
/// the label never paints under its control and is
/// never truncated to fit. Unchanged at the default
/// text size on every page except where the label
/// already overlapped.
/// v0.0.160: sidebar search field top: the fixed 42
/// at the default text size, shifted below the
/// measured heading line at font_size 17 (the
/// "Settings" heading ink overlapped the field).
/// The field (28 tall) still ends above the list
/// top (80) at font_size 17 (44 + 28 = 72).
fn sidebar_search_y(m: &markhor_theme::Metrics) -> i32 {
    42.max(14 + (m.heading_font_size * m.line_height_factor).ceil() as i32
        + m.spacing_xs)
}

fn control_col_off(ctx: &cairo::Context, labels: &[&str], default_off: i32, m: &markhor_theme::Metrics) -> i32 {
    let widest = labels.iter()
        .map(|l| markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, l).0.ceil() as i32)
        .max().unwrap_or(0);
    default_off.max(widest + m.label_control_gap)
}

/// v0.0.162: segmented-button row layout (the
/// Scrolling page honest limit: at font_size 17
/// "Traditional", "Automatic", "When scrolling",
/// "Jump to page" and "Jump to position" all
/// ellipsised inside their fixed 110/100/130/130/
/// 150 widths, and the Scroll-bars row already
/// ended at +536 in the 520 content column at the
/// default text size). Each button is at least its
/// measured label need (ink + spacing_xs insets;
/// the label inset yields below that, so ink is
/// the hard floor) and keeps its default width
/// while the row fits the content column. When it
/// does not fit, slack above the needs shrinks
/// first (widest slack first); if the measured
/// needs still do not fit beside the label, the
/// row stacks — label on its own row, buttons
/// below at the content edge, wrapping only if
/// they exceed the whole column. Pure: painting
/// and the SETTINGS_LINES log share it.
struct SegmentedLayout {
    start_off: i32,
    /// (offset, row, width) per button.
    cells: Vec<(i32, i32, i32)>,
    rows: i32,
    end_off: i32,
    min_slack: i32,
}

fn segmented_layout(cw: i32, default_start: i32, label_w: i32,
                    defaults: &[i32], needs: &[i32], gap: i32,
                    label_gap: i32) -> SegmentedLayout {
    let gap = gap.max(0);
    let mut widths: Vec<i32> = defaults.iter().zip(needs.iter())
        .map(|(d, n)| (*d).max(*n).max(0)).collect();
    let total = |ws: &[i32]| -> i32 {
        ws.iter().sum::<i32>() + gap * (ws.len().saturating_sub(1) as i32)
    };
    let mut start = default_start;
    let mut row0 = 0;
    if start + total(&widths) > cw {
        // Shrink slack above the measured needs.
        let mut excess = start + total(&widths) - cw;
        while excess > 0 {
            let Some(i) = (0..widths.len())
                .max_by_key(|&i| widths[i] - needs[i].max(0)) else { break };
            let slack = widths[i] - needs[i].max(0);
            if slack <= 0 { break; }
            let cut = slack.min(excess);
            widths[i] -= cut;
            excess -= cut;
        }
        if start + total(&widths) > cw {
            // Stack: label row, then buttons at the
            // content edge (label stays whole; the
            // label_w/label_gap floor is why shifting
            // left cannot save this row).
            let _ = (label_w, label_gap);
            start = 0;
            row0 = 1;
        }
    }
    // Pack into rows (one row whenever it fits).
    let mut cells = Vec::new();
    let (mut off, mut row, mut end) = (start, row0, start);
    for &w in widths.iter() {
        let w = w.min(cw.max(0));
        if off > start && off + w > cw {
            row += 1;
            off = start;
        }
        cells.push((off, row, w));
        end = end.max(off + w);
        off += w + gap;
    }
    let min_slack = widths.iter().zip(needs.iter())
        .map(|(w, n)| w - n).min().unwrap_or(0);
    SegmentedLayout { start_off: start, cells, rows: row + 1,
                      end_off: end, min_slack }
}

/// v0.0.162: Auto-hide delay stepper layout (the
/// value "0.00 s" ellipsised to "0.0..." in its
/// fixed 60 box at font_size 17). The value box
/// widens for the measured widest value
/// ("2.00 s", the 2000 ms clamp) plus spacing_xs
/// insets and the + button shifts right with it;
/// on narrow windows the whole stepper shifts
/// left so it stays inside the content column
/// with the row label whole. Default geometry
/// (stepper +300, value +338 in 60, + at +406)
/// is unchanged. Returns (stepper_off,
/// value_off, value_max, plus_off, end_off).
fn autohide_layout(cw: i32, label_w: i32, value_ink_w: i32,
                   spacing_xs: i32, spacing_sm: i32,
                   label_gap: i32) -> (i32, i32, i32, i32, i32) {
    let gap = spacing_sm.max(0);
    let value_max = 60.max(value_ink_w + 2 * spacing_xs.max(0));
    // Stepper: [-] gap value gap [+], 30-wide ends.
    let stepper_w = 30 + gap + value_max + gap + 30;
    let floor = (label_w + label_gap).max(0);
    let start = (cw - stepper_w).clamp(floor, 300.max(floor));
    let value_off = start + 30 + gap;
    let plus_off = value_off + value_max + gap;
    (start, value_off, value_max, plus_off, plus_off + 30)
}

/// v0.0.238: Motion duration stepper grid (STATUS
/// v0.0.237 gap: at font_size 17 / 800 wide with the
/// widened sidebar the fixed 110 label / 86 value
/// boxes ellipsised "Mission …" / "300→…" and the
/// forced two-column grid (cell 260) overflowed the
/// ~470 content column). Label and value columns
/// grow to the measured longest label / widest
/// value (spacing_xs gaps, 26-wide stepper ends);
/// two columns only when two measured cells fit
/// cw, otherwise one column of eight rows and the
/// page scrolls. Default geometry unchanged apart
/// from the 1 px label-slack yield above (cell
/// 260, pitch 36, two columns at cw 520). Pure;
/// painting and the SETTINGS_MOTION
/// log share it.
struct MotionStepperLayout {
    cols: i32,
    rows: i32,
    cell: i32,
    col_pitch: i32,
    label_col: i32,
    minus_off: i32,
    value_off: i32,
    value_box: i32,
    plus_off: i32,
    pitch: i32,
    end: i32,
}

fn motion_stepper_layout(count: i32, cw: i32, label_w: i32, value_w: i32,
                         spacing_xs: i32, spacing_sm: i32,
                         control_h: i32) -> MotionStepperLayout {
    let gap = spacing_xs.max(0);
    let mut label_col = 110.max(label_w);
    let mut value_box = 86.max(value_w);
    let cell_of = |label_col: i32, value_box: i32| {
        label_col + gap + 26 + gap + value_box + gap + 26
    };
    // Two columns while they fit: shrink slack
    // above the measured needs first (segmented_
    // layout precedent) — at the default text size
    // the widest value ink is 87 in the old 86 box,
    // so the label column yields 1 px (110 -> 109)
    // and the grid stays two-column with the value
    // whole. If the measured needs themselves do
    // not fit twice, one column at full measured
    // width (whole labels win over column count).
    if 2 * cell_of(label_col, value_box) > cw {
        let mut excess = (2 * cell_of(label_col, value_box) - cw + 1) / 2;
        let shrink = excess.min((label_col - label_w).max(0));
        label_col -= shrink;
        excess -= shrink;
        let shrink = excess.min((value_box - value_w).max(0));
        value_box -= shrink;
    }
    let minus_off = label_col + gap;
    let value_off = minus_off + 26 + gap;
    let plus_off = value_off + value_box + gap;
    let cell = plus_off + 26;
    let cols = if 2 * cell <= cw { 2 } else { 1 };
    if cols == 1 {
        // Restore full measured columns.
        label_col = 110.max(label_w);
        value_box = 86.max(value_w);
    }
    let minus_off = label_col + gap;
    let value_off = minus_off + 26 + gap;
    let plus_off = value_off + value_box + gap;
    let cell = plus_off + 26;
    let col_pitch = if cols == 2 { (cw / 2).max(cell) } else { cell };
    MotionStepperLayout {
        cols,
        rows: (count + cols - 1) / cols,
        cell,
        col_pitch,
        label_col,
        minus_off,
        value_off,
        value_box,
        plus_off,
        pitch: 36.max(control_h + spacing_sm.max(0)),
        end: (cols - 1) * col_pitch + cell,
    }
}

/// v0.0.239: wrapped switch-label row geometry
/// (STATUS v0.0.238 gap: at font_size 17 narrow the
/// Appearance switch labels wrap to two lines centred
/// on the control span inside the single-line pitch,
/// so the second line nearly touched the next row).
/// The first line stays on the control line (same
/// top offset a single line centres at), wrapped
/// lines flow below it, and the row returns the
/// extra height beyond one line — the wrap_extra
/// convention — so sequential callers shift rows
/// below by it and the gap to the next row equals
/// the single-line row gap. Single-line rows return
/// extra 0 (geometry unchanged). Pure; painting and
/// the SETTINGS_APPEARANCE log share it. Returns
/// (top_off, block_h, extra).
fn switch_wrap_layout(lines: i32, line_h: i32,
                      control_h: i32) -> (i32, i32, i32) {
    let lines = lines.max(1);
    let line_h = line_h.max(0);
    let top_off = ((control_h - line_h) / 2).max(0);
    (top_off, lines * line_h, (lines - 1) * line_h)
}

/// v0.0.180 (owner screenshot): Settings content bands
/// tiled the FULL window height and the page painter
/// translated by the scroll offset with no viewport
/// clip, so scrolled rows painted above the grouped
/// card, under the status band, and the card top sat
/// almost touching the section heading. The card is
/// now the scroll viewport: bands tile the card only,
/// content is offset so the page heading (content
/// y=18) rests card_padding below the card top, hits
/// are clamped to the card, and the scroll range ends
/// with the content bottom card_padding above the
/// card bottom. One helper shared by paint, hits,
/// wheel and scrollbar so they cannot disagree.
/// v0.0.227 page scaffold (audit D): ONE first-row y
/// and heading position for every Settings page,
/// from the settings_page_top / settings_heading_gap
/// tokens (was 52/60/64 by page). Pure.

/// v0.0.248 Login Screen choices: (key, title,
/// [(value, label, detail)]). One table for the
/// page buttons and the preview modal.
fn login_choices(key: &str) -> (&'static str, &'static [(&'static str, &'static str, &'static str)]) {
    match key {
        "position" => ("Login Box Position", &[
            ("center", "Centre", "The login box sits in the middle of the screen."),
            ("left", "Left", "The login box hugs the left edge."),
            ("right", "Right", "The login box hugs the right edge."),
            ("top", "Top", "The login box sits near the top."),
            ("bottom", "Bottom", "The login box sits near the bottom."),
        ]),
        "style" => ("Login Box Style", &[
            ("none", "No Box", "Picture and password float on the wallpaper, the classic look."),
            ("card", "Card", "A frosted theme card behind the login controls."),
            ("minimal", "Minimal", "No box at all: a soft scrim follows the column so type reads on any wallpaper. Box opacity sets the scrim strength."),
        ]),
        "avatar_shape" => ("User Picture Shape", &[
            ("circle", "Circle", "A round user picture."),
            ("squircle", "Squircle", "A rounded-square user picture."),
        ]),
        "alignment" => ("Column Alignment", &[
            ("center", "Centred", "Clock, picture, name and field share a centre line."),
            ("left", "Left", "Everything shares one left edge, like a page."),
        ]),
        "clock_position" => ("Clock Position", &[
            ("top", "Top Centre", "Date and clock at the top of the screen."),
            ("above", "Above Login Box", "Date and clock travel with the login box."),
            ("hidden", "Hidden", "No clock on the login screen."),
        ]),
        "clock_format" => ("Clock Format", &[
            ("24", "24-Hour", "For example 17:45."),
            ("12", "12-Hour", "For example 5:45 PM."),
        ]),
        "logo_position" => ("Logo Position", &[
            ("below", "Below Login Box", "The Markhor logo under the password field."),
            ("top-left", "Top Left", "The Markhor logo in the top-left corner."),
            ("bottom", "Bottom Centre", "The Markhor logo centred at the bottom."),
        ]),
        "density" => ("Spacing", &[
            ("compact", "Compact", "Tighter padding and gaps throughout."),
            ("balanced", "Balanced", "The standard Markhor spacing."),
            ("spacious", "Spacious", "More air between every element."),
        ]),
        "clock_size" => ("Clock Size", &[
            ("small", "Small", "A modest clock."),
            ("medium", "Medium", "The standard lock clock."),
            ("large", "Large", "A big statement clock."),
        ]),
        "clock_weight" => ("Clock Weight", &[
            ("normal", "Regular", "Light, quiet numerals."),
            ("semibold", "Semibold", "In between."),
            ("bold", "Bold", "Strong numerals."),
        ]),
        "clock_font" => ("Clock Font", &[
            ("theme", "Theme Font", "Follow the desktop font."),
            ("sans", "Sans", "The system sans font."),
            ("serif", "Serif", "The system serif font."),
            ("mono", "Monospaced", "Fixed-width numerals."),
        ]),
        "date_format" => ("Date Format", &[
            ("full", "Full", "Thursday, December 17."),
            ("short", "Short", "Thu 17 Dec."),
            ("numeric", "Numeric", "2026-12-17."),
        ]),
        "avatar_ring" => ("Picture Ring", &[
            ("none", "None", "No ring around the picture."),
            ("accent", "Accent", "A ring in the login accent colour."),
            ("white", "White", "A white ring."),
        ]),
        "input_style" => ("Password Field", &[
            ("pill", "Pill", "The classic rounded pill."),
            ("rounded", "Rounded", "A softly rounded rectangle."),
            ("underline", "Underlined", "Just a line, no box."),
            ("glass", "Frosted Glass", "Translucent, the wallpaper shows through, one thin accent hairline."),
        ]),
        "logo_variant" => ("Logo Style", &[
            ("auto", "Automatic", "White on dark, black on light."),
            ("white", "White", "The white Markhor circle."),
            ("black", "Black", "The black Markhor circle."),
            ("accent", "Accent", "The Markhor head in the accent colour."),
            ("mono", "Quiet Mark", "Just the Markhor head, no circle, in the ground ink."),
        ]),
        "background" => ("Login Background", &[
            ("wallpaper", "Wallpaper", "Your wallpaper, blurred if you like."),
            ("gradient", "Gradient", "A deep accent gradient."),
            ("solid", "Solid", "The plain theme background."),
        ]),
        _ => ("Login Accent", &[
            ("theme", "Theme", "Follow the desktop accent colour."),
            ("blue", "Blue", "Blue password ring."),
            ("green", "Green", "Green password ring."),
            ("orange", "Orange", "Orange password ring."),
            ("pink", "Pink", "Pink password ring."),
            ("graphite", "Graphite", "Graphite password ring."),
        ]),
    }
}

fn login_value_label(key: &str, value: &str) -> String {
    login_choices(key).1.iter()
        .find(|(v, _, _)| *v == value)
        .map(|(_, l, _)| l.to_string())
        .unwrap_or_else(|| value.to_string())
}

/// v0.0.248: mini login screen, painted with the
/// SAME pure layout markhor-lock uses (1280x720
/// design space scaled into `rect`), so the
/// Settings preview and the real lock screen can
/// never disagree. Pure paint, writes nothing.
fn paint_login_preview_uncached(ctx: &cairo::Context, rect: (i32, i32, i32, i32),
                       c: &markhor_core::login::LoginCfg,
                       m: &markhor_theme::Metrics, t: &Theme) {
    use markhor_core::login::login_layout_font;
    let (dw, dh) = (1280.0f64, 720.0f64);
    let s = (rect.2 as f64 / dw).min(rect.3 as f64 / dh).max(0.01);
    let ox = rect.0 as f64 + (rect.2 as f64 - dw * s) / 2.0;
    let oy = rect.1 as f64 + (rect.3 as f64 - dh * s) / 2.0;
    let _ = ctx.save();
    markhor_render::rounded_rect(ctx, ox, oy, dw * s, dh * s, 12.0);
    ctx.clip();
    ctx.translate(ox, oy);
    ctx.scale(s, s);
    let mut spec = markhor_theme::wallpaper::Store::load().effective(0, t);
    if !c.wallpaper_image.is_empty() {
        spec.source = markhor_theme::wallpaper::Source::Image {
            file: c.wallpaper_image.clone() };
        spec.change_with_appearance = false;
        spec.dark_file = None;
    }
    let accent0 = c.accent_hex().map(|h| t.colors.c(h))
        .unwrap_or_else(|| t.colors.c(&t.colors.accent));
    if c.background == "wallpaper" && c.wallpaper_blur {
        // Real blur, as the lock does it: paint small,
        // scale back up with smoothing (was a sharp
        // picture plus a scrim, so the preview lied).
        let small = markhor_render::new_surface(160, 90);
        if let Ok(sctx) = cairo::Context::new(&small) {
            markhor_render::paint_wallpaper(&sctx, &spec, t,
                0.0, 0.0, 160.0, 90.0);
        }
        let _ = ctx.save();
        ctx.scale(dw / 160.0, dh / 90.0);
        let _ = ctx.set_source_surface(&small, 0.0, 0.0);
        ctx.source().set_filter(cairo::Filter::Good);
        let _ = ctx.paint();
        let _ = ctx.restore();
    } else if c.background == "wallpaper" {
        markhor_render::paint_wallpaper(ctx, &spec, t, 0.0, 0.0, dw, dh);
    } else {
        markhor_render::paint_login_ground(ctx, dw, dh, &c.background,
            accent0, t.colors.c(&t.colors.background));
    }
    if c.background == "wallpaper" && (c.wallpaper_blur || c.wallpaper_dim > 0.0) {
        // The real screen frost-blurs; the preview
        // shows the dim plus a light scrim so blur
        // on/off still reads at this size.
        let a = c.wallpaper_dim;
        markhor_render::set(ctx, Rgba(0.0, 0.0, 0.0, a.min(0.9)));
        ctx.rectangle(0.0, 0.0, dw, dh);
        let _ = ctx.fill();
    }
    let mut l = login_layout_font(1280, 720, c, m.font_size);
    let dark_ground = c.background != "solid" || t.mode == "dark";
    let white = if dark_ground { Rgba(1.0, 1.0, 1.0, 0.97) }
        else { t.colors.c(&t.colors.text) };
    let ink = if c.style == "card" { t.colors.c(&t.colors.text) } else { white };
    let accent = c.accent_hex().map(|h| t.colors.c(h))
        .unwrap_or_else(|| t.colors.c(&t.colors.accent));
    // 0.1.2: same column edge and scrim as the real lock.
    let left_al = c.alignment == "left";
    let col_x = l.content_x as f64;
    if c.style == "minimal" {
        markhor_render::paint_login_scrim(ctx, dw, dh, &c.position,
            dark_ground, c.box_opacity);
    }
    let centred = |cx: f64, y: f64, size: f64, wgt: markhor_render::Weight,
                   col: Rgba, text: &str| {
        if left_al {
            markhor_render::draw_text(ctx, col_x, y, &m.font_family,
                size, wgt, col, text);
        } else {
            markhor_render::draw_text_box(ctx, cx - 400.0, y, 800.0,
                &m.font_family, size, wgt, col, text, true);
        }
    };
    if c.clock_position != "hidden" {
        // Same measured edge clamp as the real lock.
        let sample = match (c.clock_format.as_str(), c.clock_seconds) {
            ("12", true) => "5:45:09 PM", ("12", false) => "5:45 PM",
            (_, true) => "17:45:09", _ => "17:45" };
        let (tw, _) = markhor_render::text_size(ctx, c.clock_family(&m.font_family),
            l.ty.clock, markhor_render::login_weight(&c.clock_weight), sample);
        let half = tw / 2.0 + 16.0;
        if half * 2.0 < dw { l.clock_cx = l.clock_cx.clamp(half, dw - half); }
        if c.show_date {
            centred(l.clock_cx, l.date_y, l.ty.date,
                markhor_render::Weight::Semibold, white.with_alpha(0.85),
                match c.date_format.as_str() {
                    "short" => "Thu 17 Dec", "numeric" => "2026-12-17",
                    _ => "Thursday, December 17" });
        }
        let clock_text = match (c.clock_format.as_str(), c.clock_seconds) {
            ("12", true) => "5:45:09 PM", ("12", false) => "5:45 PM",
            (_, true) => "17:45:09", _ => "17:45" };
        if left_al {
            markhor_render::draw_text(ctx, col_x, l.clock_y,
                c.clock_family(&m.font_family), l.ty.clock,
                markhor_render::login_weight(&c.clock_weight), white,
                clock_text);
        } else {
            markhor_render::draw_text_box(ctx, l.clock_cx - 400.0, l.clock_y, 800.0,
                c.clock_family(&m.font_family), l.ty.clock,
                markhor_render::login_weight(&c.clock_weight), white,
                clock_text, true);
        }
    }
    if c.style == "card" {
        markhor_render::fill_rounded(ctx, l.box_x as f64, l.box_y as f64,
            l.box_w as f64, l.box_h as f64, c.box_radius,
            t.colors.c(&t.colors.surface).with_alpha(c.box_opacity));
        markhor_render::stroke_rounded(ctx, l.box_x as f64, l.box_y as f64,
            l.box_w as f64, l.box_h as f64, c.box_radius,
            t.colors.c(&t.colors.border).with_alpha(0.7), 1.5);
    } // minimal painted its scrim above, before the type
    let user = markhor_core::login::display_name(
        &std::env::var("USER").unwrap_or_else(|_| "user".into()));
    let avatar_x = if left_al { col_x }
        else { l.cx - c.avatar_size as f64 / 2.0 };
    let field_x = if left_al { col_x } else { l.cx - l.pill_w / 2.0 };
    if c.show_avatar {
        let size = c.avatar_size as f64;
        let (ax, ay) = (avatar_x, l.avatar_y as f64);
        let radius = if c.avatar_shape == "squircle" { size * 0.28 } else { size / 2.0 };
        let pic = if !c.avatar_image.is_empty() {
            Some(std::path::PathBuf::from(&c.avatar_image))
        } else {
            let f = markhor_core::home_dir().join(".face");
            f.exists().then_some(f)
        }.and_then(|p| markhor_render::load_image_surface(&p));
        if let Some(surf) = pic {
            let _ = ctx.save();
            markhor_render::rounded_rect(ctx, ax, ay, size, size, radius);
            ctx.clip();
            let (iw, ih) = (surf.width() as f64, surf.height() as f64);
            let sc = (size / iw.max(1.0)).max(size / ih.max(1.0));
            ctx.translate(ax + (size - iw * sc) / 2.0, ay + (size - ih * sc) / 2.0);
            ctx.scale(sc, sc);
            let _ = ctx.set_source_surface(&surf, 0.0, 0.0);
            let _ = ctx.paint();
            let _ = ctx.restore();
        } else {
            let initial: String = user.chars().next().unwrap_or('?')
                .to_uppercase().collect();
            markhor_render::paint_login_initial(ctx, ax, ay, size, radius,
                &initial, &m.font_family, ink, c.style == "card");
        }
    }
    if c.show_avatar && c.avatar_ring != "none" {
        let size = c.avatar_size as f64;
        let radius = if c.avatar_shape == "squircle" { size * 0.28 } else { size / 2.0 };
        markhor_render::stroke_rounded(ctx, avatar_x - 2.0,
            l.avatar_y as f64 - 2.0, size + 4.0, size + 4.0, radius + 2.0,
            if c.avatar_ring == "white" { Rgba(1.0, 1.0, 1.0, 0.95) } else { accent }, 1.5);
    }
    if !c.greeting.is_empty() {
        centred(l.cx, l.greeting_y as f64, l.ty.greeting,
            markhor_render::Weight::Normal, ink.with_alpha(0.78), &c.greeting);
    }
    if c.show_username {
        centred(l.cx, l.user_y as f64, l.ty.user,
            markhor_render::Weight::Semibold, ink, &user);
    }
    markhor_render::paint_login_field(ctx, field_x,
        l.pill_y as f64, l.pill_w, l.pill_h as f64, &c.input_style,
        accent, c.style == "card", ink);
    let inset = if left_al { 20.0 } else { 0.0 };
    markhor_render::draw_text_box_vcenter(ctx, field_x + inset,
        l.pill_y as f64, l.pill_w - 2.0 * inset, l.pill_h as f64,
        &m.font_family, l.ty.input, markhor_render::Weight::Normal,
        if c.input_style == "underline" || c.input_style == "glass" {
            ink.with_alpha(0.72) }
        else { Rgba(0.42, 0.42, 0.46, 1.0) },
        "Enter Password", !left_al);
    if c.show_logo {
        markhor_render::paint_login_logo(ctx, l.logo_x as f64, l.logo_y as f64,
            c.logo_size as f64, &c.logo_variant, dark_ground, accent);
    }
    if c.show_power {
        for (i, label) in ["Sleep", "Restart", "Shut Down"].iter().enumerate() {
            let x = 1280.0 - 28.0 - (3 - i) as f64 * (l.power_w as f64 + 10.0) + 10.0;
            markhor_render::fill_rounded(ctx, x, l.power_y as f64, l.power_w as f64, l.power_h as f64,
                18.0, Rgba(0.0, 0.0, 0.0, 0.22));
            markhor_render::stroke_rounded(ctx, x, l.power_y as f64, l.power_w as f64, l.power_h as f64,
                18.0, Rgba(1.0, 1.0, 1.0, 0.24), 1.0);
            markhor_render::draw_text_box_vcenter(ctx, x, l.power_y as f64,
                l.power_w as f64, l.power_h as f64, &m.font_family, l.ty.small,
                markhor_render::Weight::Semibold, Rgba(1.0,1.0,1.0,0.96), label, true);
        }
    }
    {
        let mut chip_x = l.chips_x as f64;
        let layout = markhor_core::read_toml_json(
            &markhor_core::config_file("keyboard.toml"))
            .get("layout").and_then(|v| v.as_str())
            .unwrap_or("us").to_uppercase();
        for text in [c.show_keyboard.then_some(layout.as_str()),
                     c.show_session.then_some("Markhor")].into_iter().flatten() {
            chip_x += markhor_render::paint_login_chip(ctx, chip_x,
                l.chips_y as f64, l.power_h as f64, &m.font_family,
                l.ty.small, text) + 10.0;
        }
    }
    let _ = ctx.restore();
    markhor_render::stroke_rounded(ctx, ox, oy, dw * s, dh * s, 12.0,
        t.colors.c(&t.colors.border), 1.0);
}

/// Cached wrapper: Settings repaints content in bands,
/// and the preview decodes a wallpaper — render once
/// per (config, rect, theme), then blit.
fn paint_login_preview(ctx: &cairo::Context, rect: (i32, i32, i32, i32),
                       c: &markhor_core::login::LoginCfg,
                       m: &markhor_theme::Metrics, t: &Theme) {
    thread_local! {
        static CACHE: std::cell::RefCell<Option<(String, cairo::ImageSurface)>> =
            const { std::cell::RefCell::new(None) };
    }
    let face_mtime = std::fs::metadata(
        markhor_core::home_dir().join(".face"))
        .and_then(|md| md.modified()).ok()
        .and_then(|tm| tm.duration_since(
            std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs()).unwrap_or(0);
    let key = format!("{:?}|{}x{}|{}|{}|{}|{}|{}|{}", c, rect.2, rect.3,
        t.mode, t.colors.accent, t.colors.surface,
        markhor_theme::wallpaper::Store::load().effective(0, t).key(),
        face_mtime, m.font_size);
    let surf = CACHE.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.as_ref().map(|(k, _)| k.as_str()) != Some(key.as_str()) {
            let surf = markhor_render::new_surface(rect.2.max(1), rect.3.max(1));
            if let Ok(cctx) = cairo::Context::new(&surf) {
                paint_login_preview_uncached(&cctx, (0, 0, rect.2, rect.3), c, m, t);
            }
            *slot = Some((key, surf));
        }
        slot.as_ref().unwrap().1.clone()
    });
    let _ = ctx.save();
    let _ = ctx.set_source_surface(&surf, rect.0 as f64, rect.1 as f64);
    let _ = ctx.paint();
    let _ = ctx.restore();
}

fn page_top(m: &markhor_theme::Metrics) -> i32 {
    m.settings_page_top.max(0)
}
fn heading_y(m: &markhor_theme::Metrics) -> i32 {
    (page_top(m) - m.settings_heading_gap.max(0)).max(0)
}
/// Content column x/width: card_x = sidebar +
/// spacing_sm, content inset grouped_card_inset
/// inside the card on both sides (was literal 24
/// from the sidebar / window edge; default exact:
/// sidebar+8+16 = sidebar+24). Pure.
fn content_column(w: i32, swd: i32, m: &markhor_theme::Metrics) -> (i32, i32) {
    let cx = swd + m.spacing_sm.max(0) + m.grouped_card_inset.max(0);
    (cx, (w - cx - m.grouped_card_inset.max(0)
        - m.spacing_sm.max(0)).max(0))
}
/// v0.0.227 status sanitiser: collapse every run of
/// whitespace (incl. the blank line in pkexec stderr
/// "...Not authorized\n\nThis incident has been
/// reported") to single spaces. The stored status
/// keeps the full words for Copy Status; paint also
/// caps at one ellipsised line. Pure.
/// Audit S14-159/054/001: source strings written with
/// alignment spaces ("Settings        reports") painted
/// as huge mid-sentence gaps. Collapse interior
/// whitespace runs; keep the leading two-space
/// secondary-line marker. Pure.
fn collapse_line(text: &str) -> String {
    let (prefix, rest) = if let Some(r) = text.strip_prefix("  ") {
        ("  ", r)
    } else { ("", text) };
    format!("{}{}", prefix,
        rest.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn collapse_status(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
/// v0.0.227 wheel steps are pitch multiples so rows
/// land whole at the card edge at rest (was +-60
/// against a 48 form pitch: offsets 60/120/180 are
/// 12/24/36 mod 48, a row ALWAYS sliced mid-glyph
/// at the card border — owner Appearance shot).
/// Content: 2 form rows; sidebar: 2 sidebar rows.
/// Scroll direction/speed tokens still apply via
/// the sign/scale the caller folds in. Pure.
fn content_wheel_step(m: &markhor_theme::Metrics) -> i32 {
    2 * m.form_row_height.max(1)
}
fn sidebar_wheel_step(m: &markhor_theme::Metrics) -> i32 {
    2 * sidebar_row_pitch(m).max(1)
}

#[derive(Clone, Copy)]
struct ContentViewport {
    card_x: i32,
    card_y: i32,
    card_w: i32,
    card_h: i32,
    /// screen_y = content_y - scroll + offset
    offset: i32,
}
fn content_viewport(w: i32, h: i32, swd: i32, m: &markhor_theme::Metrics) -> ContentViewport {
    // v0.0.227: card inset spacing_sm from the
    // sidebar/window edge, content grouped_card_inset
    // inside it (content_column). Default exact:
    // card_x = swd+8, content x = swd+24.
    let (cx, cw) = content_column(w, swd, m);
    let gy = m.grouped_card_top;
    // Card bottom stays above the status band
    // (status_band_height token, was literal 40).
    let gh = (h - status_band_h(m).max(0) - m.spacing_sm - gy).max(0);
    ContentViewport {
        card_x: cx - m.grouped_card_inset.max(0),
        card_y: gy,
        card_w: cw + 2 * m.grouped_card_inset.max(0),
        card_h: gh,
        // Heading (content y = heading_y) rests
        // grouped_card_inset below the card top.
        offset: gy + m.grouped_card_inset - heading_y(m),
    }
}
fn content_scroll_max(h: i32, m: &markhor_theme::Metrics, content_h: i32) -> i32 {
    let vp = content_viewport(0, h, 0, m);
    (content_h + vp.offset - vp.card_y - vp.card_h + m.card_padding).max(0)
}

/// Is content rect (y, h) visible in the band being
/// painted? No band (non-band paint) = everything
/// visible. Pure.
fn band_visible(band: Option<(i32, i32)>, y: i32, h: i32) -> bool {
    match band {
        None => true,
        Some((top, bottom)) => y < bottom && top < y + h.max(1),
    }
}

/// Keyboard content scroll (dev wallpaper-scroll fix:
/// PageDown/PageUp/Home/End did nothing on ANY
/// Settings page — only the About-app dialog had
/// them). One page is the card viewport less one
/// form row of overlap, so a row of context survives
/// the jump; clamped at both ends like wheel/drag.
/// Pure.
fn content_key_scroll(key: &markhor_appkit::Key, current: i32,
                      max_off: i32, h: i32,
                      m: &markhor_theme::Metrics) -> Option<i32> {
    let page = (content_viewport(0, h, 0, m).card_h
                - m.form_row_height.max(1)).max(1);
    let next = match key {
        markhor_appkit::Key::PageDown => current + page,
        markhor_appkit::Key::PageUp => current - page,
        markhor_appkit::Key::Home => 0,
        markhor_appkit::Key::End => max_off,
        _ => return None,
    };
    Some(next.clamp(0, max_off.max(0)))
}

/// Decoded wallpaper-source bound: previews and tiles
/// never show more than this many pixels on the long
/// side (preview height is capped well under it), so
/// a 2560x1440 gallery image is held at preview
/// scale, not full-res, and 48 cached sources stay
/// in the tens of MB. A performance bound, like the
/// icon scaled-variant cache — not a design token.
const WP_SOURCE_MAX_PX: i32 = 768;
const WP_SOURCE_CACHE: usize = 48;

/// Downscaled source size for an original of (w, h):
/// long side capped, aspect kept, never upscaled. Pure.
fn wp_source_size(w: i32, h: i32) -> (i32, i32) {
    let long = w.max(h).max(1);
    if long <= WP_SOURCE_MAX_PX {
        return (w.max(1), h.max(1));
    }
    let s = WP_SOURCE_MAX_PX as f64 / long as f64;
    (((w as f64 * s).round() as i32).max(1),
     ((h as f64 * s).round() as i32).max(1))
}

/// v0.0.224 Settings main content scrollbar geometry —
/// ONE helper for paint (node 13) and press/drag, so
/// they can never disagree. Track in the card gutter at
/// the window's right edge (thumb 6 px at w-10), inset
/// spacing_sm top/bottom inside the card; page = card_h.
fn content_scrollbar(w: i32, h: i32, sidebar_w: i32, scroll: i32,
                     content_h: i32, m: &markhor_theme::Metrics) -> Option<SidebarScrollbar> {
    let vp = content_viewport(w, h, sidebar_w, m);
    let max_off = content_scroll_max(h, m, content_h);
    if max_off <= 0 {
        return None;
    }
    let track_y = vp.card_y + m.spacing_sm;
    let track_h = (vp.card_h - 2 * m.spacing_sm).max(1);
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        track_y, track_h, vp.card_h, max_off, scroll.clamp(0, max_off));
    Some(SidebarScrollbar {
        track_x: w - 10, track_y, track_h, thumb_y, thumb_h,
        max_off, page: vp.card_h,
    })
}

#[derive(Clone, Copy)]
struct SidebarScrollbar {
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    max_off: i32,
    page: i32,
}

fn sidebar_scrollbar(swd: i32, h: i32, visible: usize, off: i32, m: &markhor_theme::Metrics) -> Option<SidebarScrollbar> {
    let view_h = h - sidebar_list_top(m) - 4;
    let max_off = visible as i32 * sidebar_row_pitch(&m) - view_h;
    if view_h <= 0 || max_off <= 0 {
        return None;
    }
    let track_y = sidebar_list_top(m);
    let track_h = view_h;
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        track_y, track_h, view_h, max_off, off.clamp(0, max_off));
    // Thumb painted 6 px wide at the sidebar's right edge,
    // ending where the divider grab zone begins.
    Some(SidebarScrollbar {
        track_x: swd - 10, track_y, track_h, thumb_y, thumb_h,
        max_off, page: view_h,
    })
}

/// v0.0.94 Notifications per-app scrollbar. Audit: the
/// page painted seen.iter().take(9) from notify-apps.json
/// (markhor-notify retains every seen app since v0.0.99), so an app past
/// the 9th that had sent a notification had no reachable
/// switch. Now the switches scroll in row units in the
/// same 9-row viewport (layout identical when every app
/// fits, no thumb; a shorter window shows fewer rows so
/// rows never run under the status line), thumb painted
/// per scrollbar_visibility in the card gutter right of
/// the switches, shared appkit scrollbar math, one
/// notif_scrollbar geometry helper shared by painting and
/// the press hit-test.
const NOTIF_TOP: i32 = 116;
fn notif_pitch(m: &markhor_theme::Metrics) -> i32 { m.two_line_row_height }
fn notif_row_h(m: &markhor_theme::Metrics) -> i32 { m.two_line_row_height - m.spacing_xs }
const NOTIF_VISIBLE: i32 = 9;

fn notif_visible_rows(h: i32, m: &markhor_theme::Metrics) -> i32 {
    ((h - 48 - NOTIF_TOP - notif_row_h(&m)) / notif_pitch(&m) + 1).clamp(1, NOTIF_VISIBLE)
}

fn notif_max_off(h: i32, total: usize, m: &markhor_theme::Metrics) -> i32 {
    (total as i32 - notif_visible_rows(h, &m)).max(0)
}

fn notif_scrollbar(x: i32, cw: i32, h: i32, total: usize, off: i32, m: &markhor_theme::Metrics) -> Option<SidebarScrollbar> {
    let visible = notif_visible_rows(h, &m);
    let max_off = notif_max_off(h, total, m);
    if max_off <= 0 {
        return None;
    }
    let track_y = NOTIF_TOP;
    let track_h = (visible - 1) * notif_pitch(&m) + notif_row_h(&m);
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        track_y, track_h, visible, max_off, off.clamp(0, max_off));
    // Thumb painted 6 px wide in the card gutter right of
    // the switch column (switches end at x+344).
    Some(SidebarScrollbar {
        track_x: x + cw - 10, track_y, track_h, thumb_y, thumb_h,
        max_off, page: visible,
    })
}

/// v0.0.155 Default Apps categories: (id, label, mimes).
/// The button cycles installed apps whose MimeType=
/// covers the category; the pick writes every mime in
/// the category to mimeapps.list (markhor-files Open With and
/// xdg-open read the same file).
const DEFAULT_APP_CATEGORIES: &[(&str, &str, &[&str])] = &[
    ("browser", "Web browser",
        &["x-scheme-handler/http", "x-scheme-handler/https", "text/html"]),
    ("mail", "Mail", &["x-scheme-handler/mailto"]),
    ("files", "File manager", &["inode/directory"]),
    ("text", "Text editor",
        &["text/plain", "text/markdown", "text/x-python",
          "text/x-rust", "text/x-shellscript", "text/x-c",
          "text/x-c++", "application/json", "text/css",
          "text/javascript", "text/x-toml", "text/x-yaml"]),
    ("image", "Image viewer",
        &["image/png", "image/jpeg", "image/gif", "image/webp", "image/svg+xml"]),
    ("pdf", "PDF viewer", &["application/pdf"]),
];

fn default_app_candidates(mimes: &[&str]) -> Vec<markhor_core::apps::AppEntry> {
    let mut out: Vec<markhor_core::apps::AppEntry> = markhor_core::apps::scan().into_iter()
        .filter(|a| a.mime_types.iter().any(|mt| mimes.contains(&mt.as_str())))
        .collect();
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out.dedup_by(|a, b| a.id == b.id);
    out
}

/// Mimes a pick may claim: only ones the app declares,
/// except a text editor (declares text/plain) and a
/// browser (declares http) cover their whole category.
/// Was: any image app claimed SVG/WebP it cannot open.
fn claimed_mimes<'a>(cat: &str, mimes: &[&'a str],
                     declared: &[String]) -> Vec<&'a str> {
    let has = |m: &str| declared.iter().any(|d| d == m);
    if (cat == "text" && has("text/plain"))
        || (cat == "browser" && has("x-scheme-handler/http"))
    {
        return mimes.to_vec();
    }
    let out: Vec<&str> = mimes.iter().copied()
        .filter(|m| has(m)).collect();
    if out.is_empty() { mimes[..1].to_vec() } else { out }
}

fn system_default_app(mime: &str) -> Option<String> {
    ["/etc/xdg/mimeapps.list",
     "/usr/share/applications/mimeapps.list",
     "/usr/share/applications/defaults.list"]
        .iter()
        .find_map(|p| markhor_core::apps::default_app_id_in(
            std::path::Path::new(p), mime))
}

fn seen_notify_apps() -> Vec<String> {
    std::fs::read_to_string(markhor_core::data_dir().join("notify-apps.json"))
        .ok()
        .and_then(|tx| serde_json::from_str::<Vec<String>>(&tx).ok())
        .unwrap_or_default()
}

/// v0.0.212 selection modal (owner defects: font /
/// wallpaper / icon pack / theme mode / cursor /
/// default apps / minimise effect / hot corners /
/// performance / colour mode all click-cycled or
/// blind-changed with no preview, and a wallpaper
/// could not be the user's own image). One generic
/// overlay card: title, optional search filter
/// (long lists), scrollable option list (wheel +
/// Up/Down), a live preview pane for the
/// highlighted option, Apply + Cancel. Highlighting
/// only paints — it never writes a config file, a
/// theme file, or mimeapps.list — so Cancel (button,
/// Esc, or click outside the card) leaves the disk
/// byte-exact. Apply closes the modal and dispatches
/// the same action the old control wrote with
/// (mode:/icontheme:/wallpaper:set:/…), so config
/// formats and live-apply semantics are unchanged.
#[derive(Clone, PartialEq)]
enum ModalKind {
    FontFamily,
    IconTheme,
    ThemeMode,
    CursorTheme,
    /// Category id from DEFAULT_APP_CATEGORIES.
    DefaultApp(String),
    MinimiseEffect,
    /// Corner id: tl / tr / bl / br.
    HotEdge(String),
    PerformanceMode,
    ColourMode,
    // v0.0.214 host-system pickers (same modal).
    KeyboardLayout,
    KeyboardVariant(String),
    SoundSink,
    // v0.0.231 depth pickers.
    SoundSource,
    /// true = output port, false = input port.
    SoundPort(bool),
    AlertSound,
    /// Output name the mode applies to.
    DisplayMode(String),
    DisplayRotation(String),
    DisplayArrange(String),
    Timezone,
    Locale,
    Printer,
    PowerProfile,
    AccelProfile,
    /// Device path (/dev/sdX) to format.
    FormatFs(String),
    /// v0.0.232: username whose account type changes.
    UserType(String),
    ProxyMode,
    CapsRemap,
    /// v0.0.248: login.toml string key.
    Login(String),
}

impl ModalKind {
    fn log_id(&self) -> String {
        match self {
            ModalKind::FontFamily => "font-family".into(),
            ModalKind::IconTheme => "icon-theme".into(),
            ModalKind::ThemeMode => "theme-mode".into(),
            ModalKind::CursorTheme => "cursor-theme".into(),
            ModalKind::DefaultApp(cat) => format!("default-app:{}", cat),
            ModalKind::MinimiseEffect => "minimise-effect".into(),
            ModalKind::HotEdge(c) => format!("hot-corner:{}", c),
            ModalKind::PerformanceMode => "performance-mode".into(),
            ModalKind::ColourMode => "colour-mode".into(),
            ModalKind::KeyboardLayout => "keyboard-layout".into(),
            ModalKind::KeyboardVariant(l) => format!("keyboard-variant:{}", l),
            ModalKind::SoundSink => "sound-sink".into(),
            ModalKind::SoundSource => "sound-source".into(),
            ModalKind::SoundPort(out) => format!(
                "sound-port-{}", if *out { "out" } else { "in" }),
            ModalKind::AlertSound => "alert-sound".into(),
            ModalKind::DisplayMode(o) => format!("display-mode:{}", o),
            ModalKind::DisplayRotation(o) =>
                format!("display-rotation:{}", o),
            ModalKind::DisplayArrange(o) =>
                format!("display-arrange:{}", o),
            ModalKind::Timezone => "timezone".into(),
            ModalKind::Locale => "locale".into(),
            ModalKind::Printer => "printer".into(),
            ModalKind::PowerProfile => "power-profile".into(),
            ModalKind::AccelProfile => "accel-profile".into(),
            ModalKind::FormatFs(d) => format!("format-fs:{}", d),
            ModalKind::UserType(u) => format!("user-type:{}", u),
            ModalKind::ProxyMode => "proxy-mode".into(),
            ModalKind::CapsRemap => "caps-remap".into(),
            ModalKind::Login(k) => format!("login:{}", k),
        }
    }
    // v0.0.229: no modal kind has a raw path field any
    // more (wallpaper own-image + Theme import/export
    // use the open panel).
}

#[derive(Clone)]
struct ModalOption {
    /// Stored value (font family, file name, theme
    /// name, mode id, app id, …).
    value: String,
    label: String,
    /// Preview detail: description, exec line, path.
    detail: String,
    /// Icon name (default apps); empty otherwise.
    icon: String,
}

#[derive(Clone)]
struct SelectionModal {
    kind: ModalKind,
    title: String,
    options: Vec<ModalOption>,
    /// Value live on disk when the modal opened.
    current: String,
    filter: String,
    filter_c: usize,
    /// Highlight index into the FILTERED list.
    sel: usize,
    /// First visible filtered row.
    scroll: i32,
    /// v0.0.224 list scrollbar thumb drag (same shape
    /// as the sidebar's) + last scroll instant for
    /// scrollbar_visibility. The thumb was painted but
    /// a press on it selected the row underneath.
    sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_scroll: std::time::Instant,
}

/// Search field only where scanning needs it.
fn modal_has_search(option_count: usize) -> bool {
    option_count > 10
}

/// Filtered option indices (label or value contains
/// the query, case-insensitive). Pure.
fn modal_filter_indices(options: &[ModalOption], filter: &str) -> Vec<usize> {
    let q = filter.trim().to_lowercase();
    options.iter().enumerate()
        .filter(|(_, o)| q.is_empty()
            || o.label.to_lowercase().contains(&q)
            || o.value.to_lowercase().contains(&q))
        .map(|(i, _)| i)
        .collect()
}

/// Selection always lands inside the filtered list
/// (0 when it is empty). Pure.
fn modal_clamp_sel(sel: usize, filtered_len: usize) -> usize {
    if filtered_len == 0 { 0 } else { sel.min(filtered_len - 1) }
}

/// Up/Down movement, clamped at both ends (no
/// wrap: the highlight never jumps past the end
/// the user is reading). Pure.
fn modal_move(sel: usize, delta: i32, filtered_len: usize) -> usize {
    if filtered_len == 0 {
        return 0;
    }
    let next = sel as i32 + delta;
    next.clamp(0, filtered_len as i32 - 1) as usize
}

/// Scroll offset that keeps `sel` visible in a
/// `visible`-row viewport, clamped to the list.
/// Pure.
fn modal_scroll_for(sel: usize, scroll: i32, visible: usize, filtered_len: usize) -> i32 {
    let visible = visible.max(1) as i32;
    let max_off = (filtered_len as i32 - visible).max(0);
    let mut off = scroll.clamp(0, max_off);
    let sel = sel as i32;
    if sel < off {
        off = sel;
    } else if sel >= off + visible {
        off = sel - visible + 1;
    }
    off.clamp(0, max_off)
}

/// The cancel-no-write decision, pure: a value is
/// written ONLY when the user applied AND the
/// highlighted value differs from what is already
/// live. Cancel, Esc, click-outside, an empty
/// filter result, and re-applying the current value
/// all write nothing — the file stays byte-exact
/// (no reserialisation churn either).
fn modal_outcome(applied: bool, chosen: Option<&str>, current: &str) -> Option<String> {
    if !applied {
        return None;
    }
    match chosen {
        Some(v) if v != current => Some(v.to_string()),
        _ => None,
    }
}

/// Apply routes through the existing dispatch
/// actions (same writers the old controls used);
/// the *-set: arms added for font / default-app /
/// minimise / corner share their cycle arms' write
/// code paths and formats. Pure.
fn modal_dispatch_action(kind: &ModalKind, value: &str) -> String {
    match kind {
        ModalKind::FontFamily => format!("fontfamily:set:{}", value),
        ModalKind::IconTheme => format!("icontheme:{}", value),
        ModalKind::ThemeMode | ModalKind::ColourMode => format!("mode:{}", value),
        ModalKind::CursorTheme => format!("cursortheme:{}", value),
        ModalKind::DefaultApp(cat) => format!("defapp-set:{}:{}", cat, value),
        ModalKind::MinimiseEffect => format!("dockminfx:set:{}", value),
        ModalKind::HotEdge(c) => format!("corner-set:{}:{}", c, value),
        ModalKind::PerformanceMode => format!("perf-mode:{}", value),
        ModalKind::KeyboardLayout => format!("host:kb-layout:{}", value),
        ModalKind::KeyboardVariant(_) => format!("host:kb-variant:{}", value),
        ModalKind::SoundSink => format!("host:sink:{}", value),
        ModalKind::SoundSource => format!("host:source:{}", value),
        ModalKind::SoundPort(out) => format!(
            "host:{}:{}", if *out { "sink-port" } else { "source-port" },
            value),
        ModalKind::AlertSound => format!("alert-sound:{}", value),
        ModalKind::DisplayMode(o) =>
            format!("host:disp-mode:{}:{}", o, value),
        ModalKind::DisplayRotation(o) =>
            format!("host:disp-rotate:{}:{}", o, value),
        ModalKind::DisplayArrange(o) =>
            format!("host:disp-arrange:{}:{}", o, value),
        ModalKind::Timezone => format!("host:timezone:{}", value),
        ModalKind::Locale => format!("host:locale:{}", value),
        ModalKind::Printer => format!("host:printer-default:{}", value),
        ModalKind::PowerProfile => format!("host:power-profile:{}", value),
        ModalKind::AccelProfile => format!("host:accel:{}", value),
        ModalKind::FormatFs(dev) => format!("host:format:{}:{}", dev, value),
        ModalKind::UserType(u) => format!("host:user-type:{}:{}", u, value),
        ModalKind::ProxyMode => format!("host:proxy-mode:{}", value),
        ModalKind::CapsRemap => format!("host:caps-remap:{}", value),
        ModalKind::Login(k) => format!("login-set:{}:{}", k, value),
    }
}

/// Modal card geometry: centred card, card_padding
/// inside, spacing_sm between regions (balanced
/// padding — every region inset is the same token
/// on all four sides). Rects are (x, y, w, h) in
/// window coordinates. Pure given the metrics.
struct ModalGeom {
    card: (i32, i32, i32, i32),
    title: (i32, i32, i32, i32),
    search: Option<(i32, i32, i32, i32)>,
    list: (i32, i32, i32, i32),
    preview: (i32, i32, i32, i32),
    path: Option<(i32, i32, i32, i32)>,
    hint: (i32, i32, i32, i32),
    hint_stacked: bool,
    cancel: (i32, i32, i32, i32),
    apply: (i32, i32, i32, i32),
    row_h: i32,
    visible: usize,
}

/// Footer keyboard hint, shared by geometry (width
/// estimate) and paint (measured wrap).
const MODAL_HINT: &str = "Up/Down preview \u{b7} Enter apply \u{b7} Esc cancel";

fn modal_geometry(w: i32, h: i32, m: &markhor_theme::Metrics,
                  has_search: bool, has_path: bool) -> ModalGeom {
    let pad = m.card_padding.max(8);
    let gap = m.spacing_sm.max(4);
    // v0.0.227: title/search/path/footer controls are
    // settings_control_height (24), same as every
    // Settings button/field — was a literal 28, so
    // modal buttons stood 4 px taller than the page
    // behind them. Body grows by the freed rows.
    let ctrl = m.settings_control_height.max(18);
    // v0.0.245: at large text the horizontal window
    // margin yields to spacing_sm (the vertical
    // margin must not — footer/Dock), so the wider
    // preview minimum below does not starve the list
    // column at font20/480. Default exact.
    let grow0 = ((m.font_size - 11.0).max(0.0) as i32) * 8;
    let h_margin = if grow0 > 0 { m.spacing_sm } else { m.spacing_xl };
    let card_w = 660.min((w - 2 * h_margin).max(280)).min(w.max(1));
    // v0.0.244: at large text the card grows taller
    // (bounded by the window margin) so wrapped
    // preview label/sample/detail fit the pane
    // instead of ellipsising; default-font geometry
    // exact (grow = 0 at font_size 11).
    let grow = grow0;
    // v0.0.245: the BOTTOM margin stays spacing_xl
    // at large text too (v0.0.244 shrank both margins
    // to spacing_sm, so the taller card ran to the
    // window's bottom edge and Cancel/Apply sat
    // behind the Dock at font20/480+640). The top
    // margin yields to spacing_sm instead, so the
    // body keeps height for the stacked hint without
    // preview ellipsis; the footer position is set
    // by the bottom margin alone. Default geometry
    // exact (centred, spacing_xl both sides).
    let (v_top, v_bottom) = if grow > 0 {
        (m.spacing_sm, m.spacing_xl)
    } else {
        (m.spacing_xl, m.spacing_xl)
    };
    let card_h = (540 + grow)
        .min((h - v_top - v_bottom).max(320)).min(h.max(1));
    let card_x = ((w - card_w) / 2).max(0);
    let card_y = if grow > 0 {
        v_top.min((h - card_h).max(0))
    } else {
        ((h - card_h) / 2).max(0)
    };
    let inner_x = card_x + pad;
    let inner_w = (card_w - 2 * pad).max(0);
    let mut y = card_y + pad;
    let title = (inner_x, y, inner_w, ctrl);
    y += ctrl + gap;
    let search = if has_search {
        let r = (inner_x, y, inner_w, ctrl);
        y += ctrl + gap;
        Some(r)
    } else {
        None
    };
    // Footer: path field (wallpaper) above the
    // Apply/Cancel row, both inside the padding.
    // v0.0.245: the keyboard hint stacks on its own
    // wrapped row above the buttons when it cannot
    // fit beside them (font20: hint ellipsised to
    // "Up/Down p..." at 480, "Enter .." at 640);
    // the list/preview body yields that height.
    // Width need is estimated from the hint length
    // at small_font_size (geometry is pure, shared
    // with press hit-testing; paint logs the
    // measured wrapped height). Inline layout is
    // unchanged when the hint fits (default/dark).
    let footer_h = ctrl;
    let btn_w = 110.min((inner_w - gap) / 2).max(60);
    let hint_need = (MODAL_HINT.chars().count() as f64
        * m.small_font_size * 0.62).ceil() as i32;
    let hint_inline_w = (inner_w - 2 * btn_w - 2 * gap).max(0);
    let hint_stacked = hint_need > hint_inline_w;
    let hint_h = if hint_stacked {
        let lines = ((hint_need + inner_w.max(1) - 1)
            / inner_w.max(1)).max(1);
        // One control height per wrapped line: the
        // measured Pango line at small_font_size is
        // taller than line_height_factor alone
        // (font20: 34 measured vs 25 factored, ctrl
        // 33); paint logs the measured height.
        lines * ctrl.max(markhor_render::line_height(
            m, m.small_font_size).ceil() as i32)
    } else {
        0
    };
    let hint_extra = if hint_stacked { hint_h + gap } else { 0 };
    let path_h = if has_path { ctrl + gap } else { 0 };
    let body_h = (card_y + card_h - pad - footer_h - gap
        - hint_extra - path_h - y).max(0);
    // v0.0.244: the preview column keeps a usable
    // minimum width on narrow cards (the list, which
    // ellipsises and searches, yields): at font20/480
    // the 55/45 split left the Time Zone preview
    // 172 wide and its wrapped label/sample/detail
    // could not fit the pane height. Wide cards keep
    // the exact 55/45 split.
    // v0.0.245: the preview minimum also grows with
    // text size, so the wrapped label/sample/detail
    // need fewer lines and the body can yield height
    // to the stacked hint + restored margin without
    // preview ellipsis (font20: 220 -> 274; at 256
    // the Addis Ababa detail still ellipsised after
    // Down Down, at 274 label+detail each drop a
    // line. The list yields, partly repaid by the
    // horizontal margin above; default exact, wide
    // cards unchanged).
    let preview_min = 220
        + ((m.font_size - 11.0).max(0.0) as i32) * 6;
    let mut list_w = ((inner_w - gap) * 55 / 100).max(0);
    if inner_w >= 360 {
        list_w = list_w.min((inner_w - gap - preview_min).max(0));
    }
    let list = (inner_x, y, list_w, body_h);
    let preview = (inner_x + list_w + gap, y,
                   (inner_w - list_w - gap).max(0), body_h);
    y += body_h + gap;
    let hint = if hint_stacked {
        let r = (inner_x, y, inner_w, hint_h);
        y += hint_h + gap;
        r
    } else {
        (inner_x, y + path_h, hint_inline_w, footer_h)
    };
    let path = if has_path {
        let r = (inner_x, y, inner_w, ctrl);
        y += ctrl + gap;
        Some(r)
    } else {
        None
    };
    let apply = (inner_x + inner_w - btn_w, y, btn_w, footer_h);
    let cancel = (apply.0 - gap - btn_w, y, btn_w, footer_h);
    let row_h = m.list_row_height.max(26);
    let visible = ((body_h / row_h).max(1)) as usize;
    ModalGeom {
        card: (card_x, card_y, card_w, card_h),
        title, search, list, preview, path, hint,
        hint_stacked, cancel, apply,
        row_h, visible,
    }
}

fn modal_in_rect(rect: (i32, i32, i32, i32), x: i32, y: i32) -> bool {
    x >= rect.0 && x < rect.0 + rect.2 && y >= rect.1 && y < rect.1 + rect.3
}

/// v0.0.224 modal list scrollbar geometry — ONE helper
/// for paint and press/drag (thumb 5 px at list right
/// edge -8, track inset 4 top/bottom; row units).
fn modal_scrollbar(geom: &ModalGeom, filtered_len: usize, scroll: i32)
    -> Option<SidebarScrollbar> {
    let max_off = (filtered_len as i32 - geom.visible as i32).max(0);
    if max_off <= 0 {
        return None;
    }
    let track_y = geom.list.1 + 4;
    let track_h = (geom.list.3 - 8).max(1);
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        track_y, track_h, geom.visible as i32, max_off,
        scroll.clamp(0, max_off));
    Some(SidebarScrollbar {
        track_x: geom.list.0 + geom.list.2 - 8,
        track_y, track_h, thumb_y, thumb_h,
        max_off, page: geom.visible as i32,
    })
}

fn modal_scrollbar_shown(modal: &SelectionModal, m: &markhor_theme::Metrics) -> bool {
    markhor_appkit::scrollbar_shown(
        &m.scrollbar_visibility,
        modal.sb_drag.is_some(),
        modal.last_scroll.elapsed().as_millis())
}

/// Minimal Xcursor reader for the cursor-theme
/// preview (the tree has no cursor-image decoder;
/// markhor-x11 loads cursors for the server, not as
/// surfaces). Picks the image chunk whose nominal
/// size is the smallest >= `want`, else the
/// largest. Returns (width, height, premultiplied
/// ARGB bytes in cairo ARgb32 native order).
/// Pure over the file bytes; None on any malformed
/// input so the preview falls back to a specimen.
fn parse_xcursor(bytes: &[u8], want: i32) -> Option<(i32, i32, Vec<u8>)> {
    let u32le = |off: usize| -> Option<u32> {
        bytes.get(off..off + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    if u32le(0)? != 0x7275_6358 {
        return None; // "Xcur"
    }
    let ntoc = u32le(12)? as usize;
    if ntoc == 0 || ntoc > 256 {
        return None;
    }
    // TOC entries at 16: (type, subtype=size, pos).
    let mut best: Option<(u32, usize)> = None;
    for i in 0..ntoc {
        let off = 16 + i * 12;
        let (ty, subtype, pos) = (u32le(off)?, u32le(off + 4)?, u32le(off + 8)? as usize);
        if ty != 0xfffd_0002 {
            continue; // image chunk
        }
        let better = match best {
            None => true,
            Some((bs, _)) => {
                let want = want.max(1) as u32;
                (subtype >= want && (bs < want || subtype < bs))
                    || (subtype < want && bs < want && subtype > bs)
            }
        };
        if better {
            best = Some((subtype, pos));
        }
    }
    let (_, pos) = best?;
    // Image chunk: header, type, subtype, version,
    // width, height, xhot, yhot, delay, pixels.
    if u32le(pos + 4)? != 0xfffd_0002 {
        return None;
    }
    let (w, h) = (u32le(pos + 16)? as usize, u32le(pos + 20)? as usize);
    if w == 0 || h == 0 || w > 512 || h > 512 {
        return None;
    }
    let px_off = pos + 36;
    let mut out = vec![0u8; w * h * 4];
    for i in 0..w * h {
        let v = u32le(px_off + i * 4)?;
        let (a, r, g, b) = ((v >> 24) & 0xff, (v >> 16) & 0xff,
                            (v >> 8) & 0xff, v & 0xff);
        // Xcursor pixels are straight ARGB; cairo
        // ARgb32 wants premultiplied native-endian.
        let pm = (a << 24) | ((r * a / 255) << 16)
            | ((g * a / 255) << 8) | (b * a / 255);
        out[i * 4..i * 4 + 4].copy_from_slice(&pm.to_le_bytes());
    }
    Some((w as i32, h as i32, out))
}

/// Cursor file for a theme + cursor name, searched
/// in the same dirs installed_cursor_themes scans.
fn cursor_file(theme: &str, name: &str) -> Option<std::path::PathBuf> {
    let mut dirs: Vec<std::path::PathBuf> = vec![
        format!("/usr/share/icons/{}/cursors", theme).into(),
    ];
    if let Ok(home) = std::env::var("HOME") {
        dirs.push(format!("{}/.local/share/icons/{}/cursors", home, theme).into());
        dirs.push(format!("{}/.icons/{}/cursors", home, theme).into());
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent().and_then(|p| p.parent()).and_then(|p| p.parent()) {
            dirs.push(d.join("assets/cursors").join(theme).join("cursors"));
            dirs.push(d.join("assets/icons").join(theme).join("cursors"));
        }
    }
    dirs.into_iter().map(|d| d.join(name)).find(|p| p.exists())
}

/// Downscale a decoded surface to at most `px` on
/// the long side (identity when already small).
fn scale_surface(src: &cairo::ImageSurface, px: i32) -> cairo::ImageSurface {
    let (iw, ih) = (src.width(), src.height());
    let longest = iw.max(ih);
    if longest <= px.max(1) || longest <= 0 {
        return src.clone();
    }
    let s = px.max(1) as f64 / longest as f64;
    let (ow, oh) = (((iw as f64 * s).round() as i32).max(1),
                    ((ih as f64 * s).round() as i32).max(1));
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

/// Cover-fit an image into a rounded rect (the
/// wallpaper thumbnail/preview paint).
fn draw_image_cover(ctx: &cairo::Context, surf: &cairo::ImageSurface,
                    x: f64, y: f64, w: f64, h: f64, radius: f64) {
    let (iw, ih) = (surf.width() as f64, surf.height() as f64);
    if iw < 1.0 || ih < 1.0 || w < 1.0 || h < 1.0 {
        return;
    }
    let s = (w / iw).max(h / ih);
    let dx = x + (w - iw * s) / 2.0;
    let dy = y + (h - ih * s) / 2.0;
    let _ = ctx.save();
    markhor_render::rounded_rect(ctx, x, y, w, h, radius);
    ctx.clip();
    ctx.translate(dx, dy);
    ctx.scale(s, s);
    let _ = ctx.set_source_surface(surf, 0.0, 0.0);
    let _ = ctx.paint();
    let _ = ctx.restore();
}

// ---- v0.0.214 host-system helpers ----
// Real backends only. Every failure surfaces the
// backend's own error (or an honest "not installed /
// needs admin" blocker) in the status line; success
// is never faked. Privileged work goes through
// pkexec (polkit prompt) — passwords are never asked
// for, stored, or logged by Settings itself.

fn cmd_exists(cmd: &str) -> bool {
    std::env::var_os("PATH").map(|paths| {
        std::env::split_paths(&paths).any(|p| p.join(cmd).is_file())
    }).unwrap_or(false)
}

fn run_cmd(cmd: &str, args: &[&str]) -> Result<String, String> {
    match std::process::Command::new(cmd).args(args).output() {
        Ok(o) if o.status.success() =>
            Ok(String::from_utf8_lossy(&o.stdout).trim().to_string()),
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
            let out = String::from_utf8_lossy(&o.stdout).trim().to_string();
            Err(format!("{} {} failed ({}): {}", cmd, args.join(" "),
                o.status.code().map(|c| c.to_string()).unwrap_or_else(|| "?".into()),
                // v0.0.227: collapse internal newlines
                // (pkexec stderr carries a blank line)
                // so the status is one logical line;
                // paint ellipsises it to the band.
                collapse_status(&if err.is_empty() { out } else { err })
                    .chars().take(180).collect::<String>()))
        }
        Err(e) => Err(format!("{} not available: {}", cmd, e)),
    }
}

/// Privileged run via polkit. Synchronous: the polkit
/// prompt is the UI while this waits; a dismissed or
/// failed prompt returns its real error.
fn pkexec_run(args: &[&str]) -> Result<String, String> {
    if !cmd_exists("pkexec") {
        return Err("administrator authentication is not available \
                    on this machine — use a terminal with sudo".into());
    }
    run_cmd("pkexec", args)
}

/// v0.0.228 (audit C §4): timedatectl talks to
/// systemd-timedated, which checks its own polkit
/// action (org.freedesktop.timedate1.set-ntp /
/// set-timezone / set-time, auth_admin_keep) with a
/// friendly message and keep-caching across the three
/// Date & Time actions. Wrapping it in pkexec replaced
/// that with the generic exec action whose message is
/// the raw argv — the owner's screenshot. Run it
/// direct; polkit policy is unchanged (not weakened).
fn timedatectl_run(args: &[&str]) -> Result<String, String> {
    if !cmd_exists("timedatectl") {
        return Err("date and time service is not available on this machine".into());
    }
    run_cmd("timedatectl", args)
}

/// Open argv in the session terminal (for interactive
/// admin tools: passwd/useradd/userdel). Honest error
/// when no terminal emulator exists.
fn spawn_terminal(argv: &[String]) -> Result<String, String> {
    let Some(wrapped) = markhor_core::apps::terminal_wrap(argv) else {
        return Err("no terminal emulator found (xfce4-terminal/kgx/xterm/\
                    gnome-terminal) — run it manually in a terminal".into());
    };
    std::process::Command::new(&wrapped[0]).args(&wrapped[1..])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| "Opened in a terminal".to_string())
        .map_err(|e| format!("could not open terminal: {}", e))
}

/// xkb evdev.lst: (! layout) code+name rows and
/// (! variant) variant + "layout: name" rows. Pure.
fn parse_xkb_lst(text: &str)
    -> (Vec<(String, String)>, Vec<(String, String, String)>)
{
    let mut layouts = Vec::new();
    let mut variants = Vec::new();
    let mut section = "";
    for line in text.lines() {
        let t = line.trim();
        if let Some(sec) = t.strip_prefix('!') {
            section = sec.trim();
            continue;
        }
        if t.is_empty() { continue; }
        match section {
            "layout" => {
                let mut it = t.splitn(2, char::is_whitespace);
                if let (Some(code), Some(name)) = (it.next(), it.next()) {
                    layouts.push((code.to_string(), name.trim().to_string()));
                }
            }
            "variant" => {
                // "nodeadkeys      de: German (no dead keys)"
                let mut it = t.splitn(2, char::is_whitespace);
                if let (Some(var), Some(rest)) = (it.next(), it.next()) {
                    if let Some((layout, name)) = rest.trim().split_once(':') {
                        variants.push((var.to_string(),
                            layout.trim().to_string(),
                            name.trim().to_string()));
                    }
                }
            }
            _ => {}
        }
    }
    (layouts, variants)
}

/// Keyboard layouts from xkb data, falling back to
/// localectl. Empty = no xkb data on this machine.
fn xkb_layouts() -> (Vec<(String, String)>, Vec<(String, String, String)>) {
    // Cached: painters look names up per band.
    static CACHE: std::sync::OnceLock<
        (Vec<(String, String)>, Vec<(String, String, String)>)> =
        std::sync::OnceLock::new();
    if let Some(v) = CACHE.get() {
        return v.clone();
    }
    let out = xkb_layouts_uncached();
    let _ = CACHE.set(out.clone());
    out
}

fn xkb_layouts_uncached() -> (Vec<(String, String)>, Vec<(String, String, String)>) {
    if let Ok(text) = std::fs::read_to_string("/usr/share/X11/xkb/rules/evdev.lst") {
        let parsed = parse_xkb_lst(&text);
        if !parsed.0.is_empty() { return parsed; }
    }
    if let Ok(out) = run_cmd("localectl", &["list-x11-keymap-layouts"]) {
        let layouts = out.lines().map(|l| (l.trim().to_string(), l.trim().to_string()))
            .filter(|(c, _)| !c.is_empty()).collect();
        return (layouts, Vec::new());
    }
    (Vec::new(), Vec::new())
}

/// Sample top row per layout for the modal preview.
fn kb_sample_row(code: &str) -> &'static str {
    match code {
        "de" | "at" | "ch" => "Q W E R T Z U I O P Ü",
        "fr" | "be" => "A Z E R T Y U I O P",
        "es" | "latam" => "Q W E R T Y U I O P Ñ",
        "ru" => "Й Ц У К Е Н Г Ш Щ З Х",
        "ua" => "Й Ц У К Е Н Г Ш Щ З Х Ї",
        "gr" => "Q W E R T Y U I O P (Greek)",
        "ara" => "ض ص ث ق ف غ ع ه خ ح ج",
        "il" => "Q W E R T Y (Hebrew)",
        "jp" => "Q W E R T Y U I O P (JIS)",
        "gb" => "Q W E R T Y U I O P £",
        _ => "Q W E R T Y U I O P",
    }
}

/// Friendly keyboard layout name from evdev.lst
/// ("us" -> "English (US)"); code only as fallback.
/// Pure given the parsed table.
fn layout_friendly_in(layouts: &[(String, String)], code: &str) -> String {
    layouts.iter().find(|(c, _)| c == code)
        .map(|(_, n)| n.clone())
        .filter(|n| n != code)
        .unwrap_or_else(|| code.to_string())
}

fn layout_friendly(code: &str) -> String {
    layout_friendly_in(&xkb_layouts().0, code)
}

/// Friendly variant name ("de"+"nodeadkeys" ->
/// "German (no dead keys)"); empty = "Default". Pure
/// given the parsed table.
fn variant_friendly_in(
    variants: &[(String, String, String)],
    layout: &str,
    var: &str,
) -> String {
    if var.is_empty() {
        return "Default".into();
    }
    variants.iter()
        .find(|(v, l, _)| v == var && l == layout)
        .map(|(_, _, n)| n.clone())
        .unwrap_or_else(|| markhor_core::names::prettify_name(var))
}

fn variant_friendly(layout: &str, var: &str) -> String {
    variant_friendly_in(&xkb_layouts().1, layout, var)
}

#[derive(Clone, Debug, PartialEq)]
struct UserRow { name: String, uid: u32, gecos: String, home: String, shell: String }

/// /etc/passwd rows. Pure.
fn parse_passwd(text: &str) -> Vec<UserRow> {
    text.lines().filter_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        if f.len() < 7 { return None; }
        Some(UserRow {
            name: f[0].to_string(),
            uid: f[2].parse().ok()?,
            gecos: f[4].split(',').next().unwrap_or("").to_string(),
            home: f[5].to_string(),
            shell: f[6].to_string(),
        })
    }).collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
struct DiskRow {
    name: String, size: String, size_bytes: u64, typ: String,
    fstype: String, mount: String, used_pct: Option<i32>,
    depth: usize, model: String, label: String,
    partlabel: String, tran: String,
    // v0.0.231 Storage depth columns.
    fsavail: u64, fsused: u64, rota: Option<bool>,
    removable: bool, uuid: String, serial: String,
    vendor: String,
    // Audit 2026-12-20 S14-269: ancestry + every
    // mountpoint + partition type, so the LUKS/LVM
    // container of the running root (its own
    // mountpoint empty) is recognisable, plus the
    // computed system-protection reason ("" = none).
    parent: String, mounts: Vec<String>,
    pttype: String, parttype: String, partuuid: String,
    hotplug: bool, protected: String,
}

const LSBLK_COLS: &str = "NAME,SIZE,TYPE,FSTYPE,MOUNTPOINT,MOUNTPOINTS,FSUSE%,FSAVAIL,FSUSED,MODEL,LABEL,PARTLABEL,TRAN,ROTA,RM,HOTPLUG,UUID,PARTUUID,SERIAL,VENDOR,PTTYPE,PARTTYPE";

/// Mountpoints Settings must never unmount, format
/// under, or power off. Pure.
fn is_system_mount(mp: &str) -> bool {
    matches!(mp, "/" | "/boot" | "/boot/efi" | "/efi" | "/home"
        | "/usr" | "/var" | "/etc" | "/opt" | "/srv" | "/root")
        || mp.starts_with("/boot/")
}

fn disk_subtree<'a>(disks: &'a [DiskRow], root: &'a DiskRow)
    -> Vec<&'a DiskRow>
{
    disks.iter().filter(|d| {
        let mut cur = *d;
        loop {
            if cur.name == root.name { return true; }
            if cur.parent.is_empty() { return false; }
            match disks.iter().find(|p| p.name == cur.parent) {
                Some(p) => cur = p,
                None => return false,
            }
        }
    }).collect()
}

fn disk_has_children(disks: &[DiskRow], d: &DiskRow) -> bool {
    disks.iter().any(|c| c.parent == d.name)
}

fn fstab_matches(d: &DiskRow, spec: &str) -> bool {
    if spec == format!("/dev/{}", d.name) { return true; }
    let eq = |k: &str, v: &str| !v.is_empty()
        && spec.strip_prefix(k).map(|s| s.eq_ignore_ascii_case(v))
            .unwrap_or(false);
    eq("UUID=", &d.uuid) || eq("PARTUUID=", &d.partuuid)
        || eq("LABEL=", d.label.trim())
        || eq("PARTLABEL=", d.partlabel.trim())
}

/// S14-269 system protection, computed for every row
/// from the whole tree + /etc/fstab + /proc/swaps.
/// A row is protected when it or anything under it
/// carries a system mount, active swap, or an fstab
/// entry (an unmounted EFI/boot/home is still the
/// system's), or it is an EFI/BIOS-boot/XBOOTLDR
/// partition by type. Pure.
fn annotate_disk_protection(disks: &mut [DiskRow],
                            fstab: &str, swaps: &str) {
    let fstab_specs: Vec<String> = fstab.lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| l.split_whitespace().next()
            .map(|s| s.to_string()))
        .filter(|s| !matches!(s.as_str(),
            "none" | "proc" | "tmpfs" | "sysfs" | "devpts"))
        .collect();
    let swap_devs: Vec<String> = swaps.lines().skip(1)
        .filter_map(|l| l.split_whitespace().next()
            .map(|s| s.to_string())).collect();
    let snapshot: Vec<DiskRow> = disks.to_vec();
    for d in disks.iter_mut() {
        let subtree = disk_subtree(&snapshot, d);
        let mut reason = String::new();
        for n in &subtree {
            if let Some(mp) = n.mounts.iter()
                .find(|mp| is_system_mount(mp))
            {
                reason = format!(
                    "protected — carries the running system ({})", mp);
                break;
            }
        }
        if reason.is_empty() {
            let pt = d.parttype.to_lowercase();
            reason = if pt.contains("c12a7328-f81f-11d2-ba4b-00a0c93ec93b")
                || pt == "0xef" || pt.contains("efi")
            {
                "protected — EFI system partition".into()
            } else if pt.contains("21686148-6449-6e6f-744e-656564454649") {
                "protected — BIOS boot partition".into()
            } else if pt.contains("bc13c2ff-59e6-4262-a352-b275fd6f7172") {
                "protected — extended boot partition".into()
            } else { String::new() };
        }
        if reason.is_empty() && subtree.iter().any(|n|
            n.mounts.iter().any(|mp| mp == "[SWAP]")
            || swap_devs.iter().any(|s| *s == format!("/dev/{}", n.name)))
        {
            reason = "protected — active swap".into();
        }
        if reason.is_empty() && subtree.iter().any(|n|
            fstab_specs.iter().any(|s| fstab_matches(n, s)))
        {
            reason = "protected — listed in /etc/fstab".into();
        }
        if reason.is_empty() && d.typ == "part" && !d.removable {
            let internal = snapshot.iter()
                .find(|p| p.name == d.parent)
                .map(|p| !p.removable && !p.hotplug).unwrap_or(true);
            let name = if !d.partlabel.trim().is_empty() {
                d.partlabel.trim().to_lowercase()
            } else { d.label.trim().to_lowercase() };
            if internal && matches!(name.as_str(),
                "efi" | "esp" | "efi system partition" | "boot"
                | "system" | "root" | "home")
            {
                reason = "protected — internal boot/system partition"
                    .into();
            }
        }
        d.protected = reason;
    }
}

/// Why formatting `d` must be refused, if it must.
/// Never mounted (self or descendant), never a
/// container with open children (LUKS/LVM/RAID in
/// use), never system/EFI/boot, partitions only. Pure.
fn format_refusal(disks: &[DiskRow], d: &DiskRow) -> Option<String> {
    if d.typ != "part" {
        return Some("only a partition can be formatted here".into());
    }
    if !d.protected.is_empty() { return Some(d.protected.clone()); }
    if disk_subtree(disks, d).iter().any(|n| !n.mounts.is_empty()) {
        return Some("mounted — unmount it first".into());
    }
    if disk_has_children(disks, d) {
        return Some("an encrypted/LVM volume on it is open —                      lock or deactivate it first".into());
    }
    None
}

fn unmount_refusal(d: &DiskRow) -> Option<String> {
    if d.mounts.iter().any(|mp| is_system_mount(mp) || mp == "[SWAP]") {
        Some("a system volume — Settings never unmounts it".into())
    } else { None }
}

fn poweroff_refusal(d: &DiskRow) -> Option<String> {
    if d.typ != "disk" {
        return Some("only a whole disk can be powered off".into());
    }
    if !d.protected.is_empty() { return Some(d.protected.clone()); }
    if !d.removable && !d.hotplug {
        return Some("an internal disk — Settings never powers it off"
            .into());
    }
    None
}

fn luks_lock_refusal(disks: &[DiskRow], d: &DiskRow) -> Option<String> {
    if !d.protected.is_empty() { return Some(d.protected.clone()); }
    if disk_subtree(disks, d).iter().any(|n| !n.mounts.is_empty()) {
        return Some("the unlocked volume is mounted".into());
    }
    if !disk_has_children(disks, d) {
        return Some("not unlocked".into());
    }
    None
}

/// Fresh disk tree + protection, read at execute time
/// so a stale snapshot can never authorise a
/// destructive action (S14-269).
fn fresh_disks() -> Result<Vec<DiskRow>, String> {
    let out = run_cmd("lsblk", &["-b", "-J", "-o", LSBLK_COLS])?;
    let mut disks = parse_lsblk_json(&out);
    annotate_disk_protection(&mut disks,
        &std::fs::read_to_string(std::env::var("MARKHOR_FSTAB_FILE")
            .unwrap_or_else(|_| "/etc/fstab".into())).unwrap_or_default(),
        &std::fs::read_to_string("/proc/swaps").unwrap_or_default());
    Ok(disks)
}

/// Execute-time guard: re-read the tree and refuse
/// `dev` unless `check` passes on the fresh row.
fn disk_guard(dev: &str,
              check: &dyn Fn(&[DiskRow], &DiskRow) -> Option<String>)
    -> Result<DiskRow, String>
{
    let disks = fresh_disks()?;
    let name = dev.strip_prefix("/dev/").unwrap_or(dev);
    let row = disks.iter().find(|d| d.name == name).cloned()
        .ok_or_else(|| "that volume is no longer present —                         nothing was done".to_string())?;
    match check(&disks, &row) {
        Some(why) => Err(format!("refused: {} is {}", dev, why)),
        None => Ok(row),
    }
}

/// S14-101: a proxy URL for display with any userinfo
/// removed — credentials in an environment proxy must
/// never reach the screen, a screenshot, or a log.
/// "http://user:pass@host:3128" -> "http://host:3128".
/// Also drops query/fragment (tokens live there). Pure.
fn redact_proxy(raw: &str) -> String {
    let raw = raw.trim();
    if raw.is_empty() { return String::new(); }
    let (scheme, rest) = match raw.split_once("://") {
        Some((s, r)) => (format!("{}://", s), r),
        None => (String::new(), raw),
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or(authority);
    if host.is_empty() { return String::new(); }
    format!("{}{}", scheme, host)
}

/// System time zone without a bus: /etc/timezone,
/// else the /etc/localtime symlink target. Pure given
/// the two reads.
fn timezone_from_files(etc_timezone: &str, localtime: &str) -> String {
    let t = etc_timezone.trim();
    if !t.is_empty() { return t.to_string(); }
    let l = localtime.trim();
    for pref in ["/usr/share/zoneinfo/", "../usr/share/zoneinfo/",
                 "zoneinfo/"] {
        if let Some(z) = l.strip_prefix(pref) {
            if !z.is_empty() { return z.to_string(); }
        }
    }
    if let Some(i) = l.find("/zoneinfo/") {
        return l[i + "/zoneinfo/".len()..].to_string();
    }
    String::new()
}

fn system_timezone() -> String {
    let files = timezone_from_files(
        &std::fs::read_to_string(std::env::var("MARKHOR_TIMEZONE_FILE")
            .unwrap_or_else(|_| "/etc/timezone".into()))
            .unwrap_or_default(),
        &std::fs::read_link("/etc/localtime")
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default());
    if !files.is_empty() { return files; }
    run_cmd("timedatectl", &["show", "-p", "Timezone", "--value"])
        .unwrap_or_default()
}

/// Partition number from a device name (sda1 -> 1,
/// nvme0n1p2 -> 2, mmcblk0p1 -> 1). Pure.
fn partition_number(name: &str) -> Option<u32> {
    let digits: String = name.chars().rev()
        .take_while(|c| c.is_ascii_digit()).collect::<String>()
        .chars().rev().collect();
    if digits.is_empty() || digits.len() == name.len() {
        return None;
    }
    digits.parse().ok()
}

/// Friendly primary storage label (audit C §3 #5):
/// "Samsung SSD 970 — 500 GB" / "Partition 1 — 465 GB
/// · ext4 (Linux) · mounted at / (62% used)".
/// Device name is the caller's secondary detail. Pure.
fn disk_friendly_label(d: &DiskRow) -> String {
    let size = if d.size_bytes > 0 {
        markhor_core::names::fmt_storage_bytes(d.size_bytes)
    } else {
        d.size.clone()
    };
    let title = if !d.label.trim().is_empty() {
        d.label.trim().to_string()
    } else if !d.partlabel.trim().is_empty() {
        d.partlabel.trim().to_string()
    } else if d.typ == "disk" && !d.model.trim().is_empty() {
        d.model.trim().to_string()
    } else if d.typ == "part" {
        match partition_number(&d.name) {
            Some(n) => format!("Partition {}", n),
            None => "Partition".into(),
        }
    } else {
        markhor_core::names::disk_type_friendly(&d.typ)
    };
    let mut parts = vec![format!("{} — {}", title, size)];
    if d.typ == "disk" && !d.tran.trim().is_empty() {
        parts.push(match d.tran.trim() {
            "usb" => "USB".into(),
            "nvme" => "NVMe".into(),
            "sata" => "SATA".into(),
            "ata" => "ATA".into(),
            "virtio" => "Virtual".into(),
            other => other.to_uppercase(),
        });
    }
    let fs = markhor_core::names::fstype_friendly(&d.fstype);
    if !fs.is_empty() {
        parts.push(fs);
    }
    if !d.mount.is_empty() {
        let used = d.used_pct
            .map(|p| format!(" ({}% used)", p)).unwrap_or_default();
        if d.mount == "[SWAP]" {
            parts.push("swap".into());
        } else {
            parts.push(format!("mounted at {}{}", d.mount, used));
        }
    }
    parts.join(" · ")
}

/// /etc/group members of sudo/admin (administrators).
/// Pure.
fn parse_admin_users(group_text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in group_text.lines() {
        let f: Vec<&str> = line.split(':').collect();
        if f.len() >= 4 && matches!(f[0], "sudo" | "admin" | "wheel") {
            for m in f[3].split(',') {
                let m = m.trim();
                if !m.is_empty() && !out.iter().any(|x: &String| x == m) {
                    out.push(m.to_string());
                }
            }
        }
    }
    out
}

/// Friendly user row: full name primary,
/// "Administrator/Standard · username" secondary.
/// Pure.
fn user_friendly_label(u: &UserRow, admins: &[String], cur: &str) -> String {
    let primary = if u.gecos.trim().is_empty() {
        u.name.clone()
    } else {
        u.gecos.trim().to_string()
    };
    let role = if admins.iter().any(|a| a == &u.name) {
        "Administrator"
    } else {
        "Standard"
    };
    let you = if u.name == cur { " · you" } else { "" };
    if primary == u.name {
        format!("{} — {}{}", primary, role, you)
    } else {
        format!("{} — {} · {}{}", primary, role, u.name, you)
    }
}

/// lsblk -J flattening (children indented). Pure.
fn parse_lsblk_json(text: &str) -> Vec<DiskRow> {
    fn walk(v: &serde_json::Value, depth: usize, parent: &str, out: &mut Vec<DiskRow>) {
        let get = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
        let mut mounts: Vec<String> = v.get("mountpoints")
            .and_then(|a| a.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string()).collect())
            .unwrap_or_default();
        let single = get("mountpoint");
        if mounts.is_empty() && !single.is_empty() {
            mounts.push(single);
        }
        let mount = mounts.first().cloned().unwrap_or_default();
        let used = get("fsuse%").trim_end_matches('%').trim().parse::<i32>().ok()
            .or_else(|| v.get("fsuse%").and_then(|x| x.as_i64()).map(|n| n as i32));
        let size_bytes = v.get("size").and_then(|x| x.as_u64())
            .or_else(|| get("size").parse::<u64>().ok()).unwrap_or(0);
        let num = |k: &str| v.get(k).and_then(|x| x.as_u64())
            .or_else(|| get(k).parse::<u64>().ok()).unwrap_or(0);
        out.push(DiskRow {
            name: get("name"), size: get("size"), size_bytes,
            typ: get("type"), fstype: get("fstype"), mount,
            used_pct: used, depth, model: get("model"),
            label: get("label"), partlabel: get("partlabel"),
            tran: get("tran"),
            fsavail: num("fsavail"), fsused: num("fsused"),
            rota: v.get("rota").and_then(|x| x.as_bool()),
            removable: v.get("rm").and_then(|x| x.as_bool())
                .unwrap_or(false),
            uuid: get("uuid"), serial: get("serial"),
            vendor: get("vendor"),
            parent: parent.to_string(), mounts,
            pttype: get("pttype"), parttype: get("parttype"),
            partuuid: get("partuuid"),
            hotplug: v.get("hotplug").and_then(|x| x.as_bool())
                .unwrap_or(false),
            protected: String::new(),
        });
        let name = get("name");
        if let Some(kids) = v.get("children").and_then(|c| c.as_array()) {
            for k in kids { walk(k, depth + 1, &name, out); }
        }
    }
    let mut out = Vec::new();
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(text) {
        if let Some(devs) = v.get("blockdevices").and_then(|b| b.as_array()) {
            for d in devs { walk(d, 0, "", &mut out); }
        }
    }
    out
}

/// timedatectl list-timezones / zoneinfo listing. Pure.
fn parse_zones(text: &str) -> Vec<String> {
    let mut out: Vec<String> = text.lines().map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty() && !l.contains(char::is_whitespace)
            && (l.contains('/') || l == "UTC" || l.starts_with("Etc")))
        .collect();
    out.sort();
    out.dedup();
    out
}

fn list_zones() -> Vec<String> {
    if let Ok(out) = run_cmd("timedatectl", &["list-timezones"]) {
        let z = parse_zones(&out);
        if !z.is_empty() { return z; }
    }
    // Fallback: walk /usr/share/zoneinfo (skip posix/
    // right/ duplicates and metadata files).
    let mut out = Vec::new();
    fn walk(dir: &std::path::Path, base: &std::path::Path, out: &mut Vec<String>) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() { walk(&p, base, out); }
                else if let Ok(rel) = p.strip_prefix(base) {
                    out.push(rel.to_string_lossy().to_string());
                }
            }
        }
    }
    let base = std::path::Path::new("/usr/share/zoneinfo");
    walk(base, base, &mut out);
    out.retain(|z| !z.starts_with("posix/") && !z.starts_with("right/")
        && !z.contains('.') && z.chars().next().map(|c| c.is_ascii_uppercase()).unwrap_or(false));
    parse_zones(&out.join("\n"))
}

/// locale -a rows worth offering (real locales, not
/// the bare C/POSIX aliases). Pure.
fn parse_locales(text: &str) -> Vec<String> {
    // S14-245: C/POSIX/C.UTF-8 are one system default,
    // not three duplicate rows; encodings of the same
    // language+territory collapse to one (UTF-8 wins).
    let mut by_base: std::collections::BTreeMap<String, String> =
        std::collections::BTreeMap::new();
    for l in text.lines().map(|l| l.trim()) {
        if l.is_empty() { continue; }
        let base = l.split('.').next().unwrap_or(l);
        let base = base.split('@').next().unwrap_or(base);
        if matches!(base, "C" | "POSIX") { continue; }
        if !l.contains('.') && !l.contains('@') { continue; }
        let modifier = l.split_once('@').map(|(_, m)| m).unwrap_or("");
        let key = format!("{}@{}", base.to_lowercase(), modifier);
        let utf8 = l.to_lowercase().contains("utf");
        match by_base.get(&key) {
            Some(old) if old.to_lowercase().contains("utf") || !utf8 => {}
            _ => { by_base.insert(key, l.to_string()); }
        }
    }
    by_base.into_values().collect()
}

/// lpstat -p printer names. Pure.
fn parse_lpstat(text: &str) -> Vec<String> {
    text.lines().filter_map(|l| {
        l.strip_prefix("printer ")
            .and_then(|r| r.split_whitespace().next())
            .map(|s| s.to_string())
    }).collect()
}

/// lpstat -l -p: (queue, description, location).
/// Pure. Description is the friendly primary name.
fn parse_lpstat_long(text: &str) -> Vec<(String, String, String)> {
    let mut out: Vec<(String, String, String)> = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("printer ") {
            if let Some(q) = rest.split_whitespace().next() {
                out.push((q.to_string(), String::new(), String::new()));
            }
        } else if let Some(v) = t.strip_prefix("Description:") {
            if let Some(last) = out.last_mut() {
                last.1 = v.trim().to_string();
            }
        } else if let Some(v) = t.strip_prefix("Location:") {
            if let Some(last) = out.last_mut() {
                last.2 = v.trim().to_string();
            }
        }
    }
    out
}

/// Friendly printer name: CUPS description, else the
/// queue name with underscores as spaces. Pure.
fn printer_friendly(queue: &str, desc: &str) -> String {
    let d = desc.trim();
    if !d.is_empty() {
        d.to_string()
    } else {
        queue.replace('_', " ")
    }
}

/// powerprofilesctl list: (profiles, current). Pure.
fn parse_power_profiles(text: &str) -> (Vec<String>, String) {
    let mut out = Vec::new();
    let mut cur = String::new();
    for line in text.lines() {
        let t = line.trim();
        let (name, active) = if let Some(r) = t.strip_prefix("* ") {
            (r, true)
        } else { (t, false) };
        if let Some(n) = name.strip_suffix(':') {
            if !n.contains(char::is_whitespace) {
                out.push(n.to_string());
                if active { cur = n.to_string(); }
            }
        }
    }
    (out, cur)
}

/// xinput list pointer devices: (id, name). Pure.
fn parse_xinput_pointers(text: &str) -> Vec<(String, String)> {
    text.lines().filter(|l| l.contains("pointer"))
        .filter_map(|l| {
            let id = l.split("id=").nth(1)?
                .split_whitespace().next()?.to_string();
            let name = l.trim_start_matches(['⎡', '⎜', '↳', ' '])
                .split("id=").next()?.trim().to_string();
            Some((id, name))
        }).collect()
}

/// Desktop & Dock toggle defaults — painter and
/// dispatch MUST agree (v0.0.214 first-click bug:
/// painter defaulted show_running/show_recents true,
/// the generic dock: dispatch defaulted false and
/// shadowed the explicit show_recents arm, so the
/// first click wrote true again and did nothing).
fn dock_default(key: &str) -> bool {
    matches!(key, "show_running" | "show_recents" | "show_indicators" | "show_stack")
}

/// Storage sizes are decimal SI (500 GB disk = 500 GB,
/// audit C §3 #21 — was 1024-divisor labelled GB).
fn fmt_bytes(n: u64) -> String {
    markhor_core::names::fmt_storage_bytes(n)
}


/// v0.0.228 About snapshot (audit C §2): real data
/// only, read once per Settings open. Serial only if
/// readable without privilege — never pkexec for About.
#[derive(Clone)]
struct AboutInfo {
    device_name: String,
    model_line: String,
    chip: String,
    memory: String,
    memory_exact: String,
    graphics: Option<String>,
    display: String,
    battery: Option<String>,
    os: String,
    kernel: String,
    serial: Option<String>,
    uptime: String,
    user: String,
    hostname: String,
    storage_line: String,
    storage_pct: i32,
    storage_detail: String,
    x_server: String,
}

/// /etc/os-release PRETTY_NAME. Pure.
fn parse_os_release(text: &str) -> String {
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("PRETTY_NAME=") {
            return v.trim().trim_matches('"').to_string();
        }
    }
    "Linux".into()
}

/// /proc/cpuinfo: (clean model, logical, physical).
/// Pure.
fn parse_cpuinfo(text: &str) -> (String, usize, usize) {
    let mut model = String::new();
    let mut logical = 0usize;
    let mut cores: Vec<(String, String)> = Vec::new();
    let (mut phys, mut core) = (String::new(), String::new());
    for line in text.lines() {
        if let Some((k, v)) = line.split_once(':') {
            let (k, v) = (k.trim(), v.trim());
            match k {
                "model name" => {
                    logical += 1;
                    if model.is_empty() {
                        model = v.to_string();
                    }
                }
                "processor" => {
                    if !phys.is_empty() || !core.is_empty() {
                        let pair = (phys.clone(), core.clone());
                        if !cores.contains(&pair) {
                            cores.push(pair);
                        }
                    }
                    phys.clear();
                    core.clear();
                }
                "physical id" => phys = v.to_string(),
                "core id" => core = v.to_string(),
                _ => {}
            }
        }
    }
    if !phys.is_empty() || !core.is_empty() {
        let pair = (phys, core);
        if !cores.contains(&pair) {
            cores.push(pair);
        }
    }
    let clean = model
        .replace("(R)", "")
        .replace("(TM)", "")
        .replace(" CPU @", " @")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (clean, logical, cores.len())
}

/// /proc/meminfo MemTotal/MemAvailable in bytes. Pure.
fn parse_meminfo(text: &str) -> (u64, u64) {
    let get = |key: &str| -> u64 {
        text.lines()
            .find_map(|l| l.strip_prefix(key))
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|n| n.parse::<u64>().ok())
            .map(|kb| kb * 1024)
            .unwrap_or(0)
    };
    (get("MemTotal:"), get("MemAvailable:"))
}

/// DMI junk filter. Pure.
fn dmi_clean(value: &str) -> Option<String> {
    let v = value.trim();
    let low = v.to_lowercase();
    if v.is_empty()
        || matches!(low.as_str(),
            "to be filled by o.e.m." | "none" | "default string"
            | "not applicable" | "not specified" | "unknown"
            | "system product name" | "0123456789")
    {
        None
    } else {
        Some(v.to_string())
    }
}

/// lspci -nn VGA/3D/Display line -> GPU name. Pure.
fn parse_lspci_gpu(text: &str) -> Option<String> {
    for line in text.lines() {
        if line.contains("VGA compatible controller")
            || line.contains("3D controller")
            || line.contains("Display controller")
        {
            let after = line.split_once(": ").map(|(_, r)| r)
                .unwrap_or(line);
            // Drop [8086:9a49] ids and (rev ..) tail.
            let mut name = after.to_string();
            while let Some(open) = name.find('[') {
                if let Some(close) = name[open..].find(']') {
                    name.replace_range(open..open + close + 1, "");
                } else {
                    break;
                }
            }
            let name = name.split(" (rev").next().unwrap_or(&name);
            let name = name.split_whitespace()
                .collect::<Vec<_>>().join(" ");
            // v0.0.249 (.67 VM): unknown PCI ids parse to
            // a bare "Device" - omit the row, never show it.
            if !name.is_empty() && name != "Device"
                && !name.starts_with("Device ") {
                return Some(name);
            }
            return None;
        }
    }
    None
}

/// df -B1 output row for a mount: (total, used, avail).
/// Pure.
fn parse_df(text: &str) -> Option<(u64, u64, u64)> {
    for line in text.lines().skip(1) {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() >= 4 {
            if let (Ok(t), Ok(u), Ok(a)) = (
                f[1].parse::<u64>(), f[2].parse::<u64>(),
                f[3].parse::<u64>(),
            ) {
                return Some((t, u, a));
            }
        }
    }
    None
}

/// Seconds -> "2 days, 3 h 20 min" / "3 h 20 min". Pure.
fn fmt_uptime(secs: u64) -> String {
    let days = secs / 86_400;
    let rest = markhor_core::names::duration_friendly(
        ((secs % 86_400) / 60) as i64);
    if days > 0 {
        if rest.is_empty() {
            format!("{} day{}", days, if days == 1 { "" } else { "s" })
        } else {
            format!("{} day{}, {}", days,
                if days == 1 { "" } else { "s" }, rest)
        }
    } else if rest.is_empty() {
        "Less than a minute".into()
    } else {
        rest
    }
}

/// 0.1.1: human chip name — drop vendor noise that pushed
/// the About chip line into an ellipsis on a real server
/// ("AMD EPYC 7551 32-Core Processor · 1 core · 2 t…").
/// Full model stays in /proc; the card also wraps now.
fn short_cpu_model(model: &str) -> String {
    let mut out = model.to_string();
    for noise in ["(R)", "(TM)", "(tm)", " Processor", " CPU", " with Radeon Graphics"] {
        out = out.replace(noise, "");
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn about_snapshot() -> AboutInfo {
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    let os = parse_os_release(&read("/etc/os-release"));
    let kernel = read("/proc/sys/kernel/osrelease").trim().to_string();
    let (cpu_model, logical, physical) =
        parse_cpuinfo(&read("/proc/cpuinfo"));
    let cpu_model = short_cpu_model(&cpu_model);
    let cores = if physical > 0 { physical } else { logical };
    let chip = if cpu_model.is_empty() {
        format!("{} cores", cores.max(1))
    } else if cores > 0 {
        // v0.0.249 (.67: 2 vCPU read "1 core"): name the
        // threads too when they differ from physical cores.
        if logical > cores {
            format!("{} · {} core{} · {} threads", cpu_model, cores,
                if cores == 1 { "" } else { "s" }, logical)
        } else {
            format!("{} · {} core{}", cpu_model, cores,
                if cores == 1 { "" } else { "s" })
        }
    } else {
        cpu_model
    };
    let (mem_total, mem_avail) = parse_meminfo(&read("/proc/meminfo"));
    let memory = markhor_core::names::fmt_memory_bytes(mem_total);
    let memory_exact = format!(
        "{:.1} GiB total, {:.1} GiB available",
        mem_total as f64 / 1_073_741_824.0,
        mem_avail as f64 / 1_073_741_824.0);
    // DMI model/vendor/serial (serial only if readable).
    let dmi = |n: &str| dmi_clean(&read(
        &format!("/sys/devices/virtual/dmi/id/{}", n)));
    let vendor = dmi("sys_vendor");
    let product = dmi("product_name")
        .or_else(|| dmi("product_family"));
    let model_line = match (&vendor, &product) {
        (Some(v), Some(p))
            if !p.to_lowercase().contains(&v.to_lowercase())
                && p.to_lowercase().replace('-', " ")
                    != v.to_lowercase() =>
            format!("{} {}", v, p),
        (Some(v), Some(_)) => v.clone(),
        (_, Some(p)) => p.clone(),
        (Some(v), None) => v.clone(),
        _ => os.clone(),
    };
    let serial = dmi("product_serial");
    let hostname = {
        let h = read("/etc/hostname").trim().to_string();
        if h.is_empty() {
            read("/proc/sys/kernel/hostname").trim().to_string()
        } else { h }
    };
    let pretty = run_cmd("hostnamectl", &["--pretty"]).ok()
        .filter(|s| !s.trim().is_empty());
    let device_name = pretty
        .filter(|s| s.trim() != hostname)
        .unwrap_or_else(|| {
            if hostname.is_empty() {
                model_line.clone()
            } else {
                hostname.clone()
            }
        });
    // GPU: lspci, else omit the row cleanly.
    let graphics = run_cmd("lspci", &["-nn"]).ok()
        .and_then(|o| parse_lspci_gpu(&o));
    // Display: friendly name + resolution/Hz.
    let (output, _, current, hz) = xrandr_first_output_hz();
    let display = if current.is_empty() {
        display_friendly(&output)
    } else {
        format!("{} · {}", display_friendly(&output),
            markhor_core::names::resolution_friendly(&current, hz))
    };
    // Battery health if present.
    let battery = match markhor_core::probe::battery() {
        markhor_core::probe::Probe::Available(v) => {
            let pct = v.get("percent").and_then(|p| p.as_i64())
                .unwrap_or(-1);
            let dev = v.get("device").and_then(|s| s.as_str())
                .unwrap_or("");
            let base = std::path::Path::new("/sys/class/power_supply")
                .join(dev);
            let read_i = |n: &str| std::fs::read_to_string(base.join(n))
                .ok().and_then(|s| s.trim().parse::<i64>().ok());
            let full = read_i("charge_full")
                .or_else(|| read_i("energy_full"));
            let design = read_i("charge_full_design")
                .or_else(|| read_i("energy_full_design"));
            let health = match (full, design) {
                (Some(f), Some(d)) if d > 0 =>
                    format!(" · {}% health", f * 100 / d),
                _ => String::new(),
            };
            Some(format!("{}% charge{}", pct, health))
        }
        _ => None,
    };
    // Storage via df (coreutils statvfs).
    let (storage_line, storage_pct, storage_detail) =
        match run_cmd("df", &["-B1", "/"]).ok()
            .and_then(|o| parse_df(&o))
        {
            Some((total, used, avail)) => {
                let pct = if total > 0 {
                    (used * 100 / total) as i32
                } else {
                    0
                };
                (
                    format!("{} of {} used · {} free",
                        markhor_core::names::fmt_storage_bytes(used),
                        markhor_core::names::fmt_storage_bytes(total),
                        markhor_core::names::fmt_storage_bytes(avail)),
                    pct,
                    format!("{} used of {} ({} free, {}%)",
                        used, total, avail, pct),
                )
            }
            None => ("Unavailable".into(), 0, "unavailable".into()),
        };
    let uptime_secs: u64 = read("/proc/uptime")
        .split_whitespace().next()
        .and_then(|n| n.parse::<f64>().ok())
        .map(|f| f as u64).unwrap_or(0);
    let cur_user = std::env::var("USER").ok()
        .filter(|u| !u.is_empty())
        .or_else(|| run_cmd("id", &["-un"]).ok())
        .unwrap_or_default();
    let full = parse_passwd(&read("/etc/passwd")).into_iter()
        .find(|u| u.name == cur_user)
        .map(|u| u.gecos.trim().to_string())
        .filter(|g| !g.is_empty());
    let user = match full {
        Some(f) if f != cur_user => format!("{} ({})", f, cur_user),
        _ => cur_user,
    };
    AboutInfo {
        device_name,
        model_line,
        chip,
        memory,
        memory_exact,
        graphics,
        display,
        battery,
        os,
        kernel: if kernel.is_empty() { "Unknown".into() } else { kernel },
        serial,
        uptime: fmt_uptime(uptime_secs),
        user,
        hostname,
        storage_line,
        storage_pct,
        storage_detail,
        x_server: x_server_version(),
    }
}

/// "X.Org X Server 21.1.16" from the server binary
/// (stderr), or an honest unknown. Cached by About.
fn x_server_version() -> String {
    for bin in ["Xorg", "Xvfb", "X"] {
        if let Ok(o) = std::process::Command::new(bin)
            .arg("-version").output()
        {
            let text = format!("{}\n{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr));
            for line in text.lines() {
                let line = line.trim();
                if line.contains("X Server") || line.starts_with("X.Org") {
                    return line.to_string();
                }
            }
        }
    }
    "X11 (server version not reported)".into()
}

/// Full text system report for support (Copy System
/// Report). Exact values live here; the card shows
/// friendly primaries.
fn system_report(info: &AboutInfo, t: &Theme) -> String {
    let mut lines = vec![
        format!("Markhor {} — System Report", markhor_core::version()),
        format!("Device: {} ({})", info.device_name, info.model_line),
        format!("Hostname: {}", info.hostname),
        format!("Chip: {}", info.chip),
        format!("Memory: {} ({})", info.memory, info.memory_exact),
    ];
    if let Some(g) = &info.graphics {
        lines.push(format!("Graphics: {}", g));
    }
    lines.push(format!("Display: {}", info.display));
    lines.push(format!("Display server: {}", info.x_server));
    if let Some(b) = &info.battery {
        lines.push(format!("Battery: {}", b));
    }
    lines.push(format!("Storage (/): {}", info.storage_detail));
    lines.push(format!("Operating system: {}", info.os));
    lines.push(format!("Kernel: {}", info.kernel));
    if let Some(s) = &info.serial {
        lines.push(format!("Serial number: {}", s));
    }
    lines.push(format!("Uptime: {}", info.uptime));
    lines.push(format!("User: {}", info.user));
    lines.push(format!(
        "Theme: {} ({}) · Icons: {} · Cursors: {} · Wallpaper: {}",
        t.name, t.mode, t.icon_theme, t.cursor_theme,
        markhor_theme::wallpaper::Store::load().effective_default(t).label()));
    lines.join("\n")
}


/// Measured "X — change" button width (v0.0.228:
/// len*8 underestimated long friendly names and
/// truncated "Built-in Audio Analog Stereo ·
/// Speakers — change" to "… — ch…").
fn change_button_width(ctx: &cairo::Context, label: &str,
                       m: &markhor_theme::Metrics, max_w: i32) -> i32 {
    let tw = markhor_render::text_size(ctx, &m.font_family, m.font_size,
        markhor_render::Weight::Normal, label).0 as i32;
    (tw + 28).clamp(150, max_w.max(150))
}


// ---- v0.0.231 HostSnap + async dispatch (audit C
// §1c.1-2, slice 8 prerequisite) ----
// Deepened host pages (Storage/Bluetooth/Displays/
// Sound) paint ONLY from a cached snapshot collected
// on a worker thread; painters never subprocess.
// Host actions run on a worker too, so a polkit
// prompt or a slow backend never freezes Settings.
// Other host pages keep their TTL caches this round;
// migrating them onto HostSnap is v0.0.232 work.

#[derive(Clone, Default)]
struct OutputInfo {
    name: String,
    connected: bool,
    primary: bool,
    current: String,
    current_hz: Option<f64>,
    pos: (i32, i32),
    rotation: String,
    /// (mode, rates Hz) in xrandr order.
    modes: Vec<(String, Vec<f64>)>,
}

/// Parse `xrandr --query` for ALL outputs. Pure.
/// Header: "HDMI-1 connected primary 1920x1080+0+0
/// (normal left inverted right x axis y axis) 527mm
/// x 296mm"; rotation word appears before the
/// parenthesised list when rotated ("... +1920+0
/// left (normal left ...)"). Mode lines indented:
/// "1920x1080 60.00*+ 59.94".
fn parse_xrandr_outputs(text: &str) -> Vec<OutputInfo> {
    let mut out: Vec<OutputInfo> = Vec::new();
    for line in text.lines() {
        if line.starts_with(|c: char| c.is_whitespace()) {
            if let Some(o) = out.last_mut() {
                if !o.connected { continue; }
                let mut toks = line.split_whitespace();
                if let Some(tok) = toks.next() {
                    let is_mode = tok.split('x').count() == 2
                        && tok.chars().all(|c| c.is_ascii_digit() || c == 'x');
                    if is_mode {
                        let mut rates: Vec<f64> = Vec::new();
                        for r in toks {
                            let star = r.contains('*');
                            if let Ok(v) = r.trim_end_matches(['*', '+'])
                                .parse::<f64>()
                            {
                                if star {
                                    o.current = tok.to_string();
                                    o.current_hz = Some(v);
                                }
                                if !rates.iter().any(|x| (x - v).abs() < 0.01) {
                                    rates.push(v);
                                }
                            }
                        }
                        if let Some(e) = o.modes.iter_mut()
                            .find(|(m, _)| m == tok)
                        {
                            for r in rates {
                                if !e.1.iter().any(|x| (x - r).abs() < 0.01) {
                                    e.1.push(r);
                                }
                            }
                        } else {
                            o.modes.push((tok.to_string(), rates));
                        }
                    }
                }
            }
            continue;
        }
        let mut toks = line.split_whitespace();
        let Some(name) = toks.next() else { continue };
        let rest: Vec<&str> = toks.collect();
        if rest.first() == Some(&"connected")
            || rest.first() == Some(&"disconnected")
        {
            let connected = rest[0] == "connected";
            let mut o = OutputInfo {
                name: name.to_string(), connected,
                rotation: "normal".into(), ..Default::default()
            };
            for (i, tok) in rest.iter().enumerate() {
                if *tok == "primary" { o.primary = true; }
                // Geometry token WxH+X+Y.
                if tok.contains('x') && tok.contains('+') {
                    if let Some((_, pos)) = tok.split_once('+') {
                        let mut it = pos.split('+');
                        o.pos = (
                            it.next().and_then(|v| v.parse().ok()).unwrap_or(0),
                            it.next().and_then(|v| v.parse().ok()).unwrap_or(0),
                        );
                    }
                    // Rotation word follows geometry.
                    if let Some(next) = rest.get(i + 1) {
                        if matches!(*next, "left" | "right" | "inverted") {
                            o.rotation = next.to_string();
                        }
                    }
                }
            }
            out.push(o);
        }
    }
    out
}

/// /proc/mounts: mountpoint -> (source, fstype, opts).
/// Pure. Octal escapes in paths are left as-is
/// (display detail only).
fn parse_proc_mounts(text: &str)
    -> std::collections::HashMap<String, (String, String, String)>
{
    let mut out = std::collections::HashMap::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() >= 4 {
            out.insert(f[1].to_string(),
                (f[0].to_string(), f[2].to_string(), f[3].to_string()));
        }
    }
    out
}

/// SMART health line from `udisksctl info -b` output
/// (Drive.Ata properties). Pure; None when the drive
/// reports no SMART data.
fn parse_udisks_smart(text: &str) -> Option<String> {
    let get = |key: &str| -> Option<String> {
        text.lines().find_map(|l| {
            let t = l.trim();
            t.strip_prefix(key)
                .and_then(|r| r.trim().strip_prefix(':'))
                .map(|v| v.trim().to_string())
        })
    };
    let failing = get("SmartFailing")?;
    let mut parts = vec![if failing == "true" {
        "SMART health: FAILING — back up now".to_string()
    } else {
        "SMART health: Verified".to_string()
    }];
    if let Some(t) = get("SmartTemperature") {
        // Kelvin in udisks2.
        if let Ok(k) = t.parse::<f64>() {
            if k > 0.0 {
                parts.push(format!("{:.0} °C", k - 273.15));
            }
        }
    }
    if let Some(s) = get("SmartPowerOnSeconds") {
        if let Ok(sec) = s.parse::<u64>() {
            if sec > 0 {
                parts.push(format!("powered on {} h", sec / 3600));
            }
        }
    }
    if let Some(n) = get("SmartNumAttributesFailing") {
        if n != "0" {
            parts.push(format!("{} failing attributes", n));
        }
    }
    Some(parts.join(" · "))
}

/// SMART line from `smartctl -H` output. Pure.
fn parse_smartctl_health(text: &str) -> Option<String> {
    for line in text.lines() {
        if line.contains("SMART overall-health") {
            if line.contains("PASSED") {
                return Some("SMART health: Verified".into());
            }
            if line.contains("FAILED") {
                return Some("SMART health: FAILING — back up now".into());
            }
        }
    }
    None
}

/// Usage-bar categories, clamped to the used total
/// in order so separate mounts can never overfill
/// the bar. Pure: (system, apps, users, other).
fn usage_categories(used: u64, system: u64, apps: u64, users: u64)
    -> (u64, u64, u64, u64)
{
    let mut left = used;
    let mut take = |v: u64| {
        let t = v.min(left);
        left -= t;
        t
    };
    let s = take(system);
    let a = take(apps);
    let u = take(users);
    (s, a, u, left)
}

/// du -sb with a hard time bound (worker thread
/// only; a hung filesystem must not hang the snap).
fn dir_size_bounded(path: &std::path::Path, secs: u64) -> Option<u64> {
    let mut child = std::process::Command::new("du")
        .args(["-sb", &path.to_string_lossy()])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn().ok()?;
    let deadline = std::time::Instant::now()
        + std::time::Duration::from_secs(secs);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(_) => return None,
        }
    }
    let out = child.wait_with_output().ok()?;
    String::from_utf8_lossy(&out.stdout).split_whitespace()
        .next().and_then(|n| n.parse::<u64>().ok())
}


// ---- v0.0.232 wave-2 parsers (pure) ----

#[derive(Clone, Default, Debug, PartialEq)]
struct NetConn {
    name: String, uuid: String, kind: String,
    device: String, active: bool,
}

#[derive(Clone, Default, Debug)]
struct NetIface {
    name: String, kind: String, state: String,
    speed: i64, mac: String, ipv4: String, ipv6: String,
}

#[derive(Clone, Default, Debug, PartialEq)]
struct PrintJob {
    id: String, printer: String, user: String, size: String,
}

/// nmcli -t fields escape ':' and '\' with backslash. Pure.
fn split_nmcli_terse(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(n) = chars.next() { cur.push(n); }
            }
            ':' => { out.push(std::mem::take(&mut cur)); }
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

/// `nmcli -t -f NAME,UUID,TYPE,DEVICE connection show`
/// (+ `--active` same shape) -> saved connections with
/// active flags by UUID. Pure.
fn parse_nmcli_conns(text: &str, active_text: &str) -> Vec<NetConn> {
    let active: Vec<String> = active_text.lines()
        .filter_map(|l| split_nmcli_terse(l).get(1).cloned())
        .collect();
    text.lines().filter_map(|l| {
        let f = split_nmcli_terse(l);
        if f.len() < 4 || f[0].is_empty() { return None; }
        Some(NetConn {
            active: active.iter().any(|u| u == &f[1]),
            name: f[0].clone(), uuid: f[1].clone(),
            kind: f[2].clone(), device: f[3].clone(),
        })
    }).collect()
}

/// Friendly connection kind. Pure.
fn conn_kind_friendly(kind: &str) -> &'static str {
    match kind {
        "802-11-wireless" => "Wi-Fi",
        "802-3-ethernet" => "Ethernet",
        "vpn" => "VPN",
        "wireguard" => "WireGuard VPN",
        "bridge" => "Bridge",
        "bond" => "Bond",
        "tun" => "Tunnel",
        _ => "Connection",
    }
}

fn is_vpn_kind(kind: &str) -> bool {
    matches!(kind, "vpn" | "wireguard")
}

/// `ip -brief addr` -> iface -> (ipv4, ipv6) first each. Pure.
fn parse_ip_brief(text: &str)
    -> std::collections::HashMap<String, (String, String)>
{
    let mut out = std::collections::HashMap::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 3 { continue; }
        let mut v4 = String::new();
        let mut v6 = String::new();
        for a in &f[2..] {
            let addr = a.split('/').next().unwrap_or(a);
            if addr.contains(':') {
                if v6.is_empty() && !addr.starts_with("fe80") {
                    v6 = addr.to_string();
                }
            } else if v4.is_empty() {
                v4 = addr.to_string();
            }
        }
        // veth/docker interfaces report "host0@if3";
        // sysfs knows them as "host0" (S14-099).
        out.insert(f[0].split('@').next().unwrap_or(f[0]).to_string(),
            (v4, v6));
    }
    out
}

/// `ip route show default` first gateway + device. Pure.
fn parse_default_route(text: &str) -> Option<(String, String)> {
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.first() == Some(&"default") {
            let mut gw = String::new();
            let mut dev = String::new();
            let mut i = 0;
            while i + 1 < f.len() {
                if f[i] == "via" { gw = f[i + 1].to_string(); }
                if f[i] == "dev" { dev = f[i + 1].to_string(); }
                i += 1;
            }
            if !gw.is_empty() { return Some((gw, dev)); }
        }
    }
    None
}

/// /etc/resolv.conf nameservers. Pure.
fn parse_resolv_conf(text: &str) -> Vec<String> {
    text.lines().filter_map(|l| {
        let t = l.trim();
        t.strip_prefix("nameserver")
            .map(|r| r.trim().to_string())
            .filter(|v| !v.is_empty())
    }).collect()
}

/// `lpstat -o` job lines: "Queue-123 user 1024 Wed 17 Dec".
/// Job id is the first token; printer is it minus -NNN. Pure.
fn parse_lpstat_jobs(text: &str) -> Vec<PrintJob> {
    text.lines().filter_map(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.len() < 3 { return None; }
        let id = f[0].to_string();
        let printer = id.rsplit_once('-')
            .filter(|(_, n)| n.chars().all(|c| c.is_ascii_digit())
                    && !n.is_empty())
            .map(|(p, _)| p.to_string())
            .unwrap_or_else(|| id.clone());
        Some(PrintJob {
            id, printer,
            user: f[1].to_string(),
            size: f[2].to_string(),
        })
    }).collect()
}

/// `scanimage -L`: "device `genesys:libusb:001:002' is a
/// Canon LiDE flatbed scanner". Pure: friendly descriptions.
fn parse_scanimage(text: &str) -> Vec<String> {
    text.lines().filter_map(|l| {
        let t = l.trim();
        let rest = t.strip_prefix("device `")?;
        let (dev, desc) = rest.split_once("' is a ")?;
        let _ = dev;
        Some(desc.trim().to_string())
    }).collect()
}

/// xinput list-props -> (natural, tapping, accel_speed).
/// Pure.
fn parse_xinput_props(text: &str)
    -> (Option<bool>, Option<bool>, Option<f64>)
{
    let mut natural = None;
    let mut tapping = None;
    let mut speed = None;
    for line in text.lines() {
        let t = line.trim();
        let val = t.rsplit(':').next().unwrap_or("").trim();
        if t.starts_with("libinput Natural Scrolling Enabled (")
            && !t.contains("Default")
        {
            natural = Some(val == "1");
        } else if t.starts_with("libinput Tapping Enabled (")
            && !t.contains("Default")
        {
            tapping = Some(val == "1");
        } else if t.starts_with("libinput Accel Speed (")
            && !t.contains("Default")
        {
            speed = val.parse::<f64>().ok();
        }
    }
    (natural, tapping, speed)
}

/// Batch 9 trackpad properties from xinput list-props.
/// Returns (click_method, scroll_method, toggles by key).
/// Only exact libinput property names are read; Default
/// rows are ignored. Pure.
fn parse_trackpad_props(text: &str)
    -> (Option<String>, Option<String>,
        std::collections::BTreeMap<String, bool>)
{
    let mut click = None;
    let mut scroll = None;
    let mut toggles = std::collections::BTreeMap::new();
    for line in text.lines() {
        let t = line.trim();
        if t.contains(" Default (") { continue; }
        let val = t.rsplit(':').next().unwrap_or("").trim();
        for (key, _, prop, _) in markhor_core::trackpad::CHOICES {
            if t.starts_with(&format!("{} (", prop)) {
                let parsed = markhor_core::trackpad::parse_choice(key, val)
                    .map(|v| v.to_string());
                if *key == "click_method" { click = parsed; }
                else { scroll = parsed; }
            }
        }
        for (key, _, prop) in markhor_core::trackpad::TOGGLES {
            if t.starts_with(&format!("{} (", prop)) {
                toggles.insert((*key).to_string(), val == "1");
            }
        }
    }
    (click, scroll, toggles)
}

/// "libinput Accel Profile Enabled (…): 1, 0" ->
/// adaptive / flat. None when no device offers it. Pure.
fn parse_accel_profile(text: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let t = l.trim();
        if t.starts_with("libinput Accel Profile Enabled (")
            && !t.contains("Default")
        {
            let v = t.rsplit(':').next().unwrap_or("").trim();
            Some(if v.starts_with('0') { "flat".into() }
                 else { "adaptive".into() })
        } else { None }
    })
}

/// LightDM config text -> (autologin-user, allow-guest).
/// Pure; last occurrence wins (drop-ins read after main).
fn parse_lightdm(text: &str) -> (String, Option<bool>) {
    let mut user = String::new();
    let mut guest = None;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('#') || t.starts_with(';') { continue; }
        if let Some((k, v)) = t.split_once('=') {
            match k.trim() {
                "autologin-user" => user = v.trim().to_string(),
                "allow-guest" => guest = Some(
                    matches!(v.trim(), "true" | "True" | "1")),
                _ => {}
            }
        }
    }
    (user, guest)
}

/// Days in month (proleptic Gregorian). Pure.
fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => if (year % 4 == 0 && year % 100 != 0)
                || year % 400 == 0 { 29 } else { 28 },
        _ => 30,
    }
}

/// Weekday of a civil date, 0 = Monday (days-from-civil,
/// Howard Hinnant's algorithm). Pure.
fn weekday_mon0(year: i32, month: u32, day: u32) -> u32 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as i64;
    let mp = ((month + 9) % 12) as i64;
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era as i64 * 146097 + doe - 719468;
    // 1970-01-01 was a Thursday (Mon0 = 3).
    (days + 3).rem_euclid(7) as u32
}

fn month_name(month: u32) -> &'static str {
    match month {
        1 => "January", 2 => "February", 3 => "March",
        4 => "April", 5 => "May", 6 => "June",
        7 => "July", 8 => "August", 9 => "September",
        10 => "October", 11 => "November", _ => "December",
    }
}

/// timedatectl set-time argument from picker parts. Pure.
fn dt_arg(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> String {
    format!("{:04}-{:02}-{:02} {:02}:{:02}:00", y, mo, d, h, mi)
}

/// Valid full name for chfn/usermod -c: no colon/comma/
/// newline (GECOS separators), 1-64 chars. Pure.
fn valid_full_name(name: &str) -> bool {
    let n = name.trim();
    !n.is_empty() && n.chars().count() <= 64
        && n.chars().all(|c| !matches!(c, ':' | ',' | '\n' | '\r')
                         && !c.is_control())
}

/// Valid CUPS queue name for lpadmin -p. Pure.
fn valid_queue_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64
        && name.chars().all(|c| c.is_ascii_alphanumeric()
                            || matches!(c, '_' | '-' | '.'))
}

#[derive(Clone, Default)]
struct HostSnap {
    page: String,
    at: Option<std::time::Instant>,
    // Bluetooth
    bt_powered: Option<bool>,
    bt_discoverable: Option<bool>,
    bt_pairable: Option<bool>,
    bt_alias: String,
    bt_devs: Vec<markhor_core::BtDevice>,
    // Sound
    snd_vol: Option<i32>,
    snd_muted: bool,
    sinks: Vec<markhor_core::SoundDevice>,
    sources: Vec<markhor_core::SoundDevice>,
    in_vol: Option<i32>,
    in_muted: bool,
    snd_apps: Vec<markhor_core::SoundApp>,
    alert_sounds: Vec<String>,
    // Displays
    outputs: Vec<OutputInfo>,
    brightness: Option<i32>,
    // Storage
    disks: Vec<DiskRow>,
    usage_total: u64,
    usage_used: u64,
    usage_free: u64,
    usage_cats: (u64, u64, u64, u64),
    home_top: Vec<(String, u64)>,
    trash_sz: Option<u64>,
    cache_sz: Option<u64>,
    downloads_sz: Option<u64>,
    apt_sz: Option<u64>,
    trim_state: String,
    /// dev path -> SMART line (or honest unavailable).
    smart: std::collections::HashMap<String, String>,
    /// mountpoint -> mount options.
    mount_opts: std::collections::HashMap<String, String>,
    // v0.0.232 wave 2.
    wifi_on: Option<bool>,
    wifi_nets: Vec<markhor_core::WifiNetwork>,
    conns: Vec<NetConn>,
    ifaces: Vec<NetIface>,
    gateway: String,
    dns: Vec<String>,
    hotspot_supported: bool,
    hotspot_active: String,
    proxy_mode: Option<String>,
    proxy_host: String,
    proxy_port: String,
    env_proxy: String,
    batt_lines: Vec<String>,
    batt_present: bool,
    charge_limit: Option<i32>,
    charge_limit_path: String,
    power_profile: Option<String>,
    ppd_present: bool,
    users: Vec<UserRow>,
    admins: Vec<String>,
    admin_group: String,
    autologin_user: String,
    autologin_supported: bool,
    guest_on: Option<bool>,
    dm_name: String,
    dt_now: String,
    dt_parts: Option<(i32, u32, u32, u32, u32)>,
    dt_tz: String,
    dt_ntp: Option<bool>,
    geoclue_present: bool,
    cups_present: bool,
    printers: Vec<String>,
    printer_desc: Vec<(String, String, String)>,
    printer_default: Option<String>,
    print_jobs: Vec<PrintJob>,
    scanners: Vec<String>,
    scanimage_present: bool,
    lpadmin_present: bool,
    kb_layout: String,
    kb_variant: String,
    xmodmap_present: bool,
    mouse_pointers: Vec<(String, String)>,
    natural_scrolling: Option<bool>,
    tapping: Option<bool>,
    accel_speed: Option<f64>,
    xinput_present: bool,
    ssh_state: String,
    smb_state: String,
    udisks_present: bool,
    fstrim_present: bool,
    storage_measuring: bool,
    cups_error: String,
    accel_profile_present: bool,
    accel_profile: String,
    click_method: Option<String>,
    scroll_method: Option<String>,
    trackpad_toggles: std::collections::BTreeMap<String, bool>,
}



/// Rewrite autologin/guest keys in a LightDM config
/// text, preserving everything else. The three keys
/// are removed wherever they were and written once
/// under [Seat:*]; off is an explicit empty
/// autologin-user, never an omission (S14-212). Pure.
fn lightdm_rewrite(text: &str, auto_user: &str, guest: bool) -> String {
    let keys = ["autologin-user", "autologin-session", "allow-guest"];
    let mut lines: Vec<String> = Vec::new();
    let mut seat_at: Option<usize> = None;
    for line in text.lines() {
        let t = line.trim();
        if t == "[Seat:*]" { seat_at = Some(lines.len()); }
        let is_key = !t.starts_with('#') && !t.starts_with(';')
            && t.split_once('=')
                .map(|(k, _)| keys.contains(&k.trim()))
                .unwrap_or(false);
        if !is_key { lines.push(line.to_string()); }
    }
    let mut block = vec![
        format!("autologin-user={}", auto_user),
        if auto_user.is_empty() {
            "autologin-session=".to_string()
        } else {
            "autologin-session=markhor".to_string()
        },
        format!("allow-guest={}", if guest { "true" } else { "false" }),
    ];
    match seat_at {
        Some(i) => {
            for (j, l) in block.drain(..).enumerate() {
                lines.insert(i + 1 + j, l);
            }
        }
        None => {
            if !lines.is_empty()
                && !lines.last().map(|l| l.trim().is_empty()).unwrap_or(false)
            {
                lines.push(String::new());
            }
            lines.push("[Seat:*]".into());
            lines.extend(block);
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// Write autologin/guest to lightdm.conf itself via
/// pkexec tee. LightDM reads conf.d first and the main
/// file LAST, so a drop-in could never clear an
/// autologin-user set in the main file (S14-212) —
/// the main file is the only place this toggle is true.
fn write_lightdm_dropin(auto_user: &str, guest: bool)
    -> Result<String, String>
{
    let dir = std::env::var("MARKHOR_LIGHTDM_DIR")
        .unwrap_or_else(|_| "/etc/lightdm".into());
    let path = format!("{}/lightdm.conf", dir);
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    let text = lightdm_rewrite(&existing, auto_user, guest);
    let mut child = std::process::Command::new("pkexec")
        .args(["tee", &path])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("administrator authentication is not \
            available: {}", e))?;
    use std::io::Write;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(text.as_bytes());
    }
    let o = child.wait_with_output()
        .map_err(|e| format!("writing {} failed: {}", path, e))?;
    if o.status.success() {
        Ok("saved (applies at next login screen)".into())
    } else {
        Err(format!("writing {} failed: {}", path,
            String::from_utf8_lossy(&o.stderr).trim()))
    }
}

/// Battery snapshot: sysfs detail (design/full capacity,
/// cycles, voltage, temperature, charge limit) + upower
/// time/rate + power-profiles state. Honest lines only.
fn collect_battery(s: &mut HostSnap) {
    let mut lines: Vec<String> = Vec::new();
    // MARKHOR_POWER_SUPPLY_DIR overrides the sysfs root
    // (proof fixtures; same shape as the passwd/lightdm
    // overrides on the Users page).
    let ps_root = std::env::var("MARKHOR_POWER_SUPPLY_DIR")
        .unwrap_or_else(|_| "/sys/class/power_supply".into());
    let batt_dir = std::fs::read_dir(&ps_root).ok()
        .and_then(|rd| rd.flatten().find(|e|
            std::fs::read_to_string(e.path().join("type"))
                .map(|t| t.trim() == "Battery").unwrap_or(false))
            .map(|e| e.path()));
    match batt_dir {
        Some(base) => {
            s.batt_present = true;
            let pct: i64 = std::fs::read_to_string(
                base.join("capacity"))
                .ok().and_then(|x| x.trim().parse().ok())
                .unwrap_or(-1);
            lines.push(format!("Charge: {}%", pct));
            let status_owned = std::fs::read_to_string(
                base.join("status")).unwrap_or_default();
            let status_raw = status_owned.trim();
            lines.push(format!("  {}", match status_raw {
                "Charging" => "Charging",
                "Discharging" => "Discharging",
                "Full" => "Fully charged",
                "Not charging" => "Not charging",
                "" => "Unknown",
                other => other,
            }));
            lines.push("  Internal battery".to_string());
            let read_i = |n: &str| std::fs::read_to_string(base.join(n))
                .ok().and_then(|x| x.trim().parse::<i64>().ok());
            let full = read_i("charge_full")
                .or_else(|| read_i("energy_full"));
            let design = read_i("charge_full_design")
                .or_else(|| read_i("energy_full_design"));
            let unit = if read_i("charge_full").is_some() {
                "mAh"
            } else { "mWh" };
            // charge_* is uAh, energy_* is uWh.
            if let (Some(f), Some(d)) = (full, design) {
                if d > 0 {
                    lines.push(format!(
                        "  Health: {}% of design capacity",
                        f * 100 / d));
                    lines.push(format!(
                        "  Capacity: {} {} of {} {} design",
                        f / 1000, unit, d / 1000, unit));
                }
            }
            if let Some(c) = read_i("cycle_count") {
                if c > 0 {
                    lines.push(format!("  Cycle count: {}", c));
                }
            }
            if let Some(uv) = read_i("voltage_now") {
                if uv > 0 {
                    lines.push(format!("  Voltage: {:.2} V",
                        uv as f64 / 1_000_000.0));
                }
            }
            if let Some(t) = read_i("temp") {
                if t > 0 {
                    lines.push(format!("  Temperature: {:.1} °C",
                        t as f64 / 10.0));
                }
            }
            if let Some(mfr) = std::fs::read_to_string(
                base.join("manufacturer"))
                .ok().map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
            {
                lines.push(format!("  Manufacturer: {}", mfr));
            }
            let limit_path = base.join("charge_control_end_threshold");
            if let Some(limit) = std::fs::read_to_string(&limit_path)
                .ok().and_then(|x| x.trim().parse::<i32>().ok())
            {
                s.charge_limit = Some(limit);
                s.charge_limit_path =
                    limit_path.to_string_lossy().to_string();
            }
        }
        None => {
            lines.push("No battery on this machine".to_string());
            lines.push("  (Normal for a desktop or virtual machine.)"
                .into());
        }
    }
    if cmd_exists("upower") {
        if let Ok(out) = run_cmd("upower", &["-e"]) {
            if let Some(dev) = out.lines().find(|l| l.contains("battery")) {
                if let Ok(info) = run_cmd("upower", &["-i", dev.trim()]) {
                    for l in info.lines() {
                        let lt = l.trim();
                        if let Some(v) = lt.strip_prefix("time to empty:") {
                            if let Some(mins) =
                                markhor_core::names::upower_time_minutes(v.trim())
                            {
                                lines.push(format!("  {} remaining",
                                    markhor_core::names::duration_friendly(mins)));
                            }
                        } else if let Some(v) =
                            lt.strip_prefix("time to full:")
                        {
                            if let Some(mins) =
                                markhor_core::names::upower_time_minutes(v.trim())
                            {
                                lines.push(format!("  {} until full",
                                    markhor_core::names::duration_friendly(mins)));
                            }
                        } else if let Some(v) =
                            lt.strip_prefix("energy-rate:")
                        {
                            let w: f64 = v.trim().trim_end_matches('W')
                                .trim().parse().unwrap_or(0.0);
                            if w > 0.0 {
                                lines.push(format!("  Using {:.0} W", w));
                            }
                        }
                    }
                }
            }
        }
    }
    s.batt_lines = lines;
    s.ppd_present = cmd_exists("powerprofilesctl");
    if s.ppd_present {
        s.power_profile = run_cmd("powerprofilesctl", &["get"]).ok()
            .map(|o| o.trim().to_string())
            .filter(|o| !o.is_empty());
    }
}

/// S14-266: empty the XDG Trash without gio. Only the
/// files/ and info/ entries under <data>/Trash are
/// removed; the Trash directory itself, symlinks'
/// targets, and anything outside it are never touched.
/// Refuses a missing/empty/root home outright.
fn empty_trash_native() -> Result<String, String> {
    let home = std::env::var("HOME").unwrap_or_default();
    if home.is_empty() || home == "/" {
        return Err("no home folder — Trash not touched".into());
    }
    let data = std::env::var("XDG_DATA_HOME").ok()
        .filter(|v| v.starts_with('/'))
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::Path::new(&home)
            .join(".local/share"));
    let trash = data.join("Trash");
    if trash.file_name().map(|n| n != "Trash").unwrap_or(true) {
        return Err("unexpected Trash path — nothing done".into());
    }
    let mut removed = 0usize;
    for sub in ["files", "info"] {
        let dir = trash.join(sub);
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.parent() != Some(dir.as_path()) { continue; }
            let is_dir = e.file_type().map(|t| t.is_dir())
                .unwrap_or(false);
            let r = if is_dir { std::fs::remove_dir_all(&p) }
                    else { std::fs::remove_file(&p) };
            if r.is_ok() && sub == "files" { removed += 1; }
        }
    }
    Ok(format!("Trash emptied ({} items)", removed))
}

/// Parse `apt list --upgradable` lines into
/// "name  old -> new" rows. Pure.
fn parse_upgradable(text: &str) -> Vec<String> {
    text.lines().filter_map(|l| {
        let l = l.trim();
        if l.is_empty() || l.starts_with("Listing") { return None; }
        let (head, rest) = l.split_once(' ')?;
        let name = head.split('/').next().unwrap_or(head);
        if name.is_empty() { return None; }
        let new = rest.split_whitespace().next().unwrap_or("");
        let old = l.split("upgradable from: ").nth(1)
            .map(|r| r.trim_end_matches(']').trim().to_string())
            .unwrap_or_default();
        Some(if old.is_empty() {
            format!("{}  {}", name, new)
        } else {
            format!("{}  {} \u{2192} {}", name, old, new)
        })
    }).collect()
}

/// S14-250/254/255: a real update check. Refreshes the
/// package lists first (unprivileged, own cache;
/// offline/failed refresh is reported, never dressed
/// as current), then lists what is upgradable. Any apt
/// failure is an error — "up to date" only when apt
/// itself succeeded and reported nothing.
fn check_updates() -> Result<Vec<String>, String> {
    if !cmd_exists("apt-get") || !cmd_exists("apt") {
        return Err("apt is not available on this machine".into());
    }
    // Unprivileged refresh into our own cache: a check
    // never needs a password, and stale system lists
    // are never presented as a fresh check.
    let home = std::env::var("HOME").unwrap_or_default();
    if home.is_empty() {
        return Err("no home folder for the package-list cache".into());
    }
    let base = std::path::Path::new(&home).join(".cache/markhor/apt");
    let lists = base.join("lists");
    let _ = std::fs::create_dir_all(lists.join("partial"));
    let _ = std::fs::create_dir_all(base.join("cache/archives/partial"));
    let lo = format!("Dir::State::lists={}", lists.display());
    let co = format!("Dir::Cache={}", base.join("cache").display());
    run_cmd("apt-get", &["update", "-qq", "-o", &lo, "-o", &co,
        "-o", "APT::Get::List-Cleanup=0"])
        .map_err(|e| format!(
            "could not refresh package lists (offline?) — \
             update state is unknown, not up to date. {}", e))?;
    let out = run_cmd("apt", &["list", "--upgradable",
        "-o", &lo, "-o", &co])
        .map_err(|e| format!(
            "apt could not list updates — state unknown. {}", e))?;
    Ok(parse_upgradable(&out))
}

/// Another action already owning this chord (parsed,
/// so modifier order cannot hide a duplicate).
fn keybind_conflict(action: &str, text: &str) -> Option<String> {
    let want = markhor_core::keybinds::parse_binding(text)?;
    markhor_core::keybinds::load().into_iter()
        .find(|(a, b)| a != action
            && markhor_core::keybinds::parse_binding(b) == Some(want))
        .map(|(a, _)| a)
}

/// Fast half of Storage (S14-256): lsblk + df + TRIM
/// state only, so disks paint in well under a second;
/// the bounded du measurements + SMART follow in the
/// full snapshot instead of blanking the page >7s.
fn collect_storage_disks(s: &mut HostSnap) {
    s.disks = fresh_disks().unwrap_or_default();
    s.disks.retain(|d| d.typ != "loop");
    s.udisks_present = cmd_exists("udisksctl");
    s.fstrim_present = cmd_exists("fstrim")
        || std::path::Path::new("/usr/sbin/fstrim").exists()
        || std::path::Path::new("/sbin/fstrim").exists();
    if let Ok(df) = run_cmd("df", &["-B1", "/"]) {
        if let Some((t, u, a)) = parse_df(&df) {
            s.usage_total = t;
            s.usage_used = u;
            s.usage_free = a;
        }
    }
    // S14-265: is-enabled exits non-zero for disabled,
    // masked and missing alike — read its word, never
    // collapse every error to "disabled".
    s.trim_state = if !s.fstrim_present {
        "unavailable (fstrim is not installed)".into()
    } else if !cmd_exists("systemctl") {
        "unknown (no systemd)".into()
    } else {
        match std::process::Command::new("systemctl")
            .args(["is-enabled", "fstrim.timer"]).output()
        {
            Ok(o) => {
                let word = String::from_utf8_lossy(&o.stdout)
                    .trim().lines().next().unwrap_or("").trim()
                    .to_string();
                if matches!(word.as_str(), "enabled" | "disabled"
                    | "masked" | "static" | "indirect"
                    | "enabled-runtime" | "disabled-runtime")
                {
                    word
                } else {
                    "unavailable (fstrim.timer not found)".into()
                }
            }
            Err(_) => "unknown (systemctl failed)".into(),
        }
    };
    for (mp, (_, _, opts)) in parse_proc_mounts(
        &std::fs::read_to_string("/proc/mounts").unwrap_or_default())
    {
        s.mount_opts.insert(mp, opts);
    }
}

fn collect_host_snap(page: &str) -> HostSnap {
    let mut s = HostSnap {
        page: page.to_string(),
        at: Some(std::time::Instant::now()),
        ..Default::default()
    };
    match page {
        "bluetooth" => {
            if let Ok(show) = run_cmd("bluetoothctl", &["show"]) {
                let (p, d, pa, alias) = markhor_core::parse_bt_adapter(&show);
                s.bt_powered = p;
                s.bt_discoverable = d;
                s.bt_pairable = pa;
                s.bt_alias = alias;
            }
            s.bt_devs = markhor_core::bt_devices();
        }
        "sound" => {
            s.snd_vol = markhor_core::sound_volume();
            s.snd_muted = markhor_core::sound_muted();
            s.sinks = markhor_core::sound_devices(false);
            s.sources = markhor_core::sound_devices(true);
            s.in_vol = markhor_core::sound_input_volume();
            s.in_muted = markhor_core::sound_input_muted();
            s.snd_apps = markhor_core::sound_apps();
            let mut sounds: Vec<String> = Vec::new();
            let home_sounds = format!(
                "{}/.local/share/sounds/freedesktop/stereo",
                std::env::var("HOME").unwrap_or_default());
            for dir in ["/usr/share/sounds/freedesktop/stereo",
                        "/usr/share/sounds", home_sounds.as_str()] {
                if let Ok(rd) = std::fs::read_dir(dir) {
                    for e in rd.flatten() {
                        let name = e.file_name().to_string_lossy().to_string();
                        if (name.ends_with(".oga") || name.ends_with(".ogg")
                            || name.ends_with(".wav"))
                            && !sounds.contains(&name)
                        {
                            sounds.push(name);
                        }
                    }
                }
                if !sounds.is_empty() { break; }
            }
            sounds.sort();
            s.alert_sounds = sounds;
        }
        "displays" => {
            if let Ok(out) = std::process::Command::new("xrandr")
                .arg("--query").output()
            {
                s.outputs = parse_xrandr_outputs(
                    &String::from_utf8_lossy(&out.stdout));
            }
            s.brightness = markhor_core::brightness_pct();
        }
        "storage" => {
            collect_storage_disks(&mut s);
            let home = std::env::var("HOME").unwrap_or_default();
            let home_p = std::path::PathBuf::from(&home);
            // All du measurements run concurrently:
            // sequentially their bounds summed to a
            // minute-plus on a cold real disk (VPS
            // smoke: still measuring at 8s). One
            // worker thread per path, worst bound
            // wins, categories stay approximate.
            let mut jobs: Vec<(String, std::path::PathBuf, u64)> =
                Vec::new();
            for p in ["/etc", "/var", "/boot"] {
                jobs.push((format!("sys:{}", p), p.into(), 6));
            }
            for p in ["/usr", "/opt"] {
                jobs.push((format!("app:{}", p), p.into(), 8));
            }
            if !home.is_empty() {
                jobs.push(("users".into(), home_p.clone(), 8));
                if let Ok(rd) = std::fs::read_dir(&home_p) {
                    for e in rd.flatten() {
                        if e.path().is_dir() {
                            jobs.push((format!("top:{}",
                                e.file_name().to_string_lossy()),
                                e.path(), 4));
                        }
                    }
                }
                jobs.push(("trash".into(),
                    home_p.join(".local/share/Trash"), 4));
                jobs.push(("cache".into(),
                    home_p.join(".cache"), 4));
                jobs.push(("downloads".into(),
                    home_p.join("Downloads"), 4));
            }
            jobs.push(("apt".into(),
                "/var/cache/apt/archives".into(), 4));
            let sizes: std::collections::HashMap<String, u64> =
                std::thread::scope(|scope| {
                    let handles: Vec<_> = jobs.iter().map(|(k, path, secs)| {
                        scope.spawn(move || {
                            (k.clone(),
                             dir_size_bounded(path, *secs))
                        })
                    }).collect();
                    handles.into_iter()
                        .filter_map(|h| h.join().ok())
                        .filter_map(|(k, v)| v.map(|n| (k, n)))
                        .collect()
                });
            let sum_pref = |pref: &str| -> u64 {
                sizes.iter()
                    .filter(|(k, _)| k.starts_with(pref))
                    .map(|(_, v)| *v).sum()
            };
            s.usage_cats = usage_categories(s.usage_used,
                sum_pref("sys:"), sum_pref("app:"),
                sizes.get("users").copied().unwrap_or(0));
            let mut rows: Vec<(String, u64)> = sizes.iter()
                .filter_map(|(k, v)| k.strip_prefix("top:")
                    .map(|n| (n.to_string(), *v)))
                .collect();
            rows.sort_by(|a, b| b.1.cmp(&a.1));
            rows.truncate(8);
            s.home_top = rows;
            s.trash_sz = sizes.get("trash").copied();
            s.cache_sz = sizes.get("cache").copied();
            s.downloads_sz = sizes.get("downloads").copied();
            s.apt_sz = sizes.get("apt").copied();
            // SMART per physical disk, honest when absent.
            for d in s.disks.iter().filter(|d| d.typ == "disk") {
                let dev = format!("/dev/{}", d.name);
                let line = if cmd_exists("udisksctl") {
                    run_cmd("udisksctl", &["info", "-b", &dev]).ok()
                        .and_then(|o| parse_udisks_smart(&o))
                } else { None };
                let line = line.or_else(|| {
                    if cmd_exists("smartctl") {
                        run_cmd("smartctl", &["-H", &dev]).ok()
                            .and_then(|o| parse_smartctl_health(&o))
                    } else { None }
                });
                s.smart.insert(dev, line.unwrap_or_else(||
                    "SMART health not available for this drive \
                     (no udisks2 SMART data / smartctl access)".into()));
            }
        }

        "network" => {
            s.wifi_on = run_cmd("nmcli", &["radio", "wifi"]).ok()
                .map(|o| o.contains("enabled"))
                .or_else(|| run_cmd("rfkill", &["list", "wifi"]).ok()
                    .map(|o| !o.contains("Soft blocked: yes")));
            s.wifi_nets = markhor_core::wifi_list();
            if cmd_exists("nmcli") {
                let all = run_cmd("nmcli",
                    &["-t", "-f", "NAME,UUID,TYPE,DEVICE",
                      "connection", "show"]).unwrap_or_default();
                let act = run_cmd("nmcli",
                    &["-t", "-f", "NAME,UUID,TYPE,DEVICE",
                      "connection", "show", "--active"])
                    .unwrap_or_default();
                s.conns = parse_nmcli_conns(&all, &act);
                // Hotspot: an active wireless conn whose
                // mode is ap; support = iw reports AP mode.
                for c in s.conns.iter().filter(|c| c.active
                    && c.kind == "802-11-wireless")
                {
                    if let Ok(mode) = run_cmd("nmcli",
                        &["-g", "802-11-wireless.mode",
                          "connection", "show", &c.uuid])
                    {
                        if mode.trim() == "ap" {
                            s.hotspot_active = c.name.clone();
                        }
                    }
                }
            }
            s.hotspot_supported = cmd_exists("nmcli")
                && run_cmd("iw", &["list"])
                    .map(|o| o.lines().any(|l|
                        l.trim() == "* AP"))
                    .unwrap_or(false);
            let addrs = run_cmd("ip", &["-brief", "addr"])
                .map(|o| parse_ip_brief(&o)).unwrap_or_default();
            if let Ok(rd) = std::fs::read_dir("/sys/class/net") {
                let mut names: Vec<String> = rd.flatten()
                    .map(|e| e.file_name().to_string_lossy().to_string())
                    .filter(|n| n != "lo").collect();
                names.sort();
                for name in names {
                    let base = std::path::Path::new("/sys/class/net")
                        .join(&name);
                    let wireless = base.join("wireless").exists();
                    let state = std::fs::read_to_string(
                        base.join("operstate"))
                        .unwrap_or_default().trim().to_string();
                    let speed: i64 = std::fs::read_to_string(
                        base.join("speed"))
                        .unwrap_or_default().trim().parse()
                        .unwrap_or(-1);
                    let mac = std::fs::read_to_string(
                        base.join("address"))
                        .unwrap_or_default().trim().to_string();
                    let (ipv4, ipv6) = addrs.get(&name)
                        .cloned().unwrap_or_default();
                    s.ifaces.push(NetIface {
                        kind: if wireless { "Wi-Fi".into() }
                              else { "Ethernet".into() },
                        name, state, speed, mac, ipv4, ipv6,
                    });
                }
            }
            if let Ok(route) = run_cmd("ip", &["route", "show", "default"]) {
                if let Some((gw, dev)) = parse_default_route(&route) {
                    s.gateway = if dev.is_empty() { gw }
                        else { format!("{} ({})", gw, dev) };
                }
            }
            s.dns = parse_resolv_conf(
                &std::fs::read_to_string("/etc/resolv.conf")
                    .unwrap_or_default());
            // Proxy: GNOME gsettings schema when present.
            if cmd_exists("gsettings") {
                if let Ok(mode) = run_cmd("gsettings",
                    &["get", "org.gnome.system.proxy", "mode"])
                {
                    s.proxy_mode = Some(mode.trim()
                        .trim_matches('\'').to_string());
                    s.proxy_host = run_cmd("gsettings",
                        &["get", "org.gnome.system.proxy.http", "host"])
                        .map(|o| o.trim().trim_matches('\'')
                             .to_string()).unwrap_or_default();
                    s.proxy_port = run_cmd("gsettings",
                        &["get", "org.gnome.system.proxy.http", "port"])
                        .map(|o| o.trim().to_string())
                        .unwrap_or_default();
                }
            }
            // Redacted at the source: userinfo never
            // enters the snapshot at all (S14-101).
            s.env_proxy = redact_proxy(&std::env::var("https_proxy")
                .or_else(|_| std::env::var("http_proxy"))
                .or_else(|_| std::env::var("HTTPS_PROXY"))
                .or_else(|_| std::env::var("HTTP_PROXY"))
                .unwrap_or_default());
        }
        "battery" => {
            collect_battery(&mut s);
        }
        "users" => {
            let passwd_all = parse_passwd(
                &std::fs::read_to_string(
                    std::env::var("MARKHOR_PASSWD_FILE")
                        .unwrap_or_else(|_| "/etc/passwd".into()))
                    .unwrap_or_default());
            let group_text = std::fs::read_to_string(
                std::env::var("MARKHOR_GROUP_FILE")
                    .unwrap_or_else(|_| "/etc/group".into()))
                .unwrap_or_default();
            s.admins = parse_admin_users(&group_text);
            s.admin_group = ["sudo", "wheel", "admin"].iter()
                .find(|g| group_text.lines().any(|l|
                    l.split(':').next() == Some(g)))
                .map(|g| g.to_string())
                .unwrap_or_else(|| "sudo".into());
            s.users = passwd_all.into_iter()
                .filter(|u| u.uid >= 1000 && u.uid < 60000)
                .collect();
            // Display manager / autologin / guest.
            let lightdm_dir = std::env::var("MARKHOR_LIGHTDM_DIR")
                .unwrap_or_else(|_| "/etc/lightdm".into());
            let mut dm_text = String::new();
            let main_conf = format!("{}/lightdm.conf", lightdm_dir);
            if std::path::Path::new(&lightdm_dir).is_dir() {
                // LightDM installed (config dir present)
                // even with no main conf / drop-ins yet.
                s.dm_name = "LightDM".into();
            }
            // LightDM order: conf.d first, main file last
            // (main wins) — read in that order below.
            let main_text = std::fs::read_to_string(&main_conf)
                .unwrap_or_default();
            let drop_dir = format!("{}/lightdm.conf.d", lightdm_dir);
            if let Ok(rd) = std::fs::read_dir(&drop_dir) {
                let mut files: Vec<_> = rd.flatten()
                    .map(|e| e.path()).collect();
                files.sort();
                for f in files {
                    if let Ok(t) = std::fs::read_to_string(&f) {
                        dm_text.push('\n');
                        dm_text.push_str(&t);
                    }
                }
                if s.dm_name.is_empty()
                    && std::path::Path::new(&drop_dir).is_dir()
                {
                    s.dm_name = "LightDM".into();
                }
            }
            dm_text.push('\n');
            dm_text.push_str(&main_text);
            if s.dm_name == "LightDM" {
                let (user, guest) = parse_lightdm(&dm_text);
                s.autologin_user = user;
                s.guest_on = guest;
                s.autologin_supported = true;
            } else if std::path::Path::new("/etc/gdm3/custom.conf").exists()
                || std::path::Path::new("/etc/gdm/custom.conf").exists()
            {
                s.dm_name = "GDM".into();
                let text = std::fs::read_to_string("/etc/gdm3/custom.conf")
                    .or_else(|_| std::fs::read_to_string(
                        "/etc/gdm/custom.conf")).unwrap_or_default();
                for line in text.lines() {
                    let t = line.trim();
                    if let Some(v) = t.strip_prefix("AutomaticLogin=") {
                        s.autologin_user = v.trim().to_string();
                    }
                }
            } else if std::path::Path::new("/etc/sddm.conf").exists() {
                s.dm_name = "SDDM".into();
            } else {
                s.dm_name = "unknown".into();
            }
        }
        "date-time" => {
            s.dt_now = run_cmd("date", &["+%A %d %B %Y, %H:%M:%S"])
                .unwrap_or_default();
            s.dt_parts = run_cmd("date", &["+%Y %m %d %H %M"]).ok()
                .and_then(|o| {
                    let f: Vec<i64> = o.split_whitespace()
                        .filter_map(|x| x.parse().ok()).collect();
                    if f.len() == 5 {
                        Some((f[0] as i32, f[1] as u32, f[2] as u32,
                              f[3] as u32, f[4] as u32))
                    } else { None }
                });
            s.dt_tz = system_timezone();
            s.dt_ntp = run_cmd("timedatectl",
                &["show", "-p", "NTP", "--value"])
                .ok().map(|o| o.trim() == "yes");
            s.geoclue_present = cmd_exists("geoclue")
                || std::path::Path::new(
                    "/usr/libexec/geoclue").exists()
                || std::path::Path::new(
                    "/usr/lib/geoclue-2.0/geoclue").exists();
        }
        "printers" => {
            s.cups_present = cmd_exists("lpstat");
            s.lpadmin_present = cmd_exists("lpadmin");
            s.scanimage_present = cmd_exists("scanimage");
            if s.cups_present {
                // S14-231/237: client present but server
                // down is its own honest state, never
                // "present; no printers".
                // -r asks the scheduler itself (-p also
                // fails when simply no queue exists).
                match run_cmd("lpstat", &["-r"]) {
                    Ok(o) if o.contains("is running") => {}
                    Ok(o) => s.cups_error = o,
                    Err(e) => s.cups_error = e,
                }
                s.printers = run_cmd("lpstat", &["-p"])
                    .map(|o| parse_lpstat(&o)).unwrap_or_default();
                if s.cups_error.is_empty() {
                s.printer_desc = run_cmd("lpstat", &["-l", "-p"])
                    .map(|o| parse_lpstat_long(&o))
                    .unwrap_or_default();
                s.printer_default = run_cmd("lpstat", &["-d"]).ok()
                    .and_then(|o| o.rsplit(':').next()
                        .map(|v| v.trim().to_string()))
                    .filter(|v| !v.is_empty()
                        && !v.contains("no system default"));
                s.print_jobs = run_cmd("lpstat", &["-o"])
                    .map(|o| parse_lpstat_jobs(&o))
                    .unwrap_or_default();
                }
            }
            if s.scanimage_present {
                s.scanners = run_cmd("scanimage", &["-L"])
                    .map(|o| parse_scanimage(&o))
                    .unwrap_or_default();
            }
        }
        "keyboard" => {
            let kv = markhor_core::read_toml_json(
                &markhor_core::config_file("keyboard.toml"));
            s.kb_layout = kv.get("layout").and_then(|v| v.as_str())
                .map(|v| v.to_string())
                .or_else(|| run_cmd("setxkbmap", &["-query"]).ok()
                    .and_then(|o| o.lines().find_map(|l|
                        l.strip_prefix("layout:")
                            .map(|v| v.trim().to_string()))))
                .unwrap_or_else(|| "us".into());
            s.kb_variant = kv.get("variant").and_then(|v| v.as_str())
                .unwrap_or("").to_string();
            s.xmodmap_present = cmd_exists("xmodmap");
        }
        "mouse" => {
            s.xinput_present = cmd_exists("xinput");
            if s.xinput_present {
                if let Ok(list) = run_cmd("xinput", &["list"]) {
                    s.mouse_pointers = parse_xinput_pointers(&list);
                    for (id, _) in &s.mouse_pointers {
                        if let Ok(prop) = run_cmd("xinput",
                            &["list-props", id])
                        {
                            let (n, tp, sp) = parse_xinput_props(&prop);
                            if s.natural_scrolling.is_none() {
                                s.natural_scrolling = n;
                            }
                            if s.tapping.is_none() { s.tapping = tp; }
                            if s.accel_speed.is_none() {
                                s.accel_speed = sp;
                            }
                            if let Some(p) = parse_accel_profile(&prop) {
                                if !s.accel_profile_present {
                                    s.accel_profile_present = true;
                                    s.accel_profile = p;
                                }
                            }
                            let (click, scroll, toggles) =
                                parse_trackpad_props(&prop);
                            if s.click_method.is_none() {
                                s.click_method = click;
                            }
                            if s.scroll_method.is_none() {
                                s.scroll_method = scroll;
                            }
                            for (k, v) in toggles {
                                s.trackpad_toggles.entry(k).or_insert(v);
                            }
                        }
                        // S14-142: never stop at the mouse —
                        // a trackpad later in the list carries
                        // the tapping property.
                        if s.natural_scrolling.is_some()
                            && s.accel_speed.is_some()
                            && s.tapping.is_some()
                            && s.accel_profile_present
                            && s.click_method.is_some()
                            && s.scroll_method.is_some()
                            && s.trackpad_toggles.len()
                                >= markhor_core::trackpad::TOGGLES.len()
                        {
                            break;
                        }
                    }
                }
            }
        }
        "general" | "privacy" => {
            let svc = |names: &[&str]| -> String {
                if !cmd_exists("systemctl") {
                    return "unknown (no systemd)".into();
                }
                for n in names {
                    if let Ok(o) = run_cmd("systemctl",
                        &["is-active", n])
                    {
                        if o.trim() == "active" {
                            return format!("on ({})", n);
                        }
                    }
                }
                "off".into()
            };
            s.ssh_state = svc(&["ssh", "sshd"]);
            s.smb_state = svc(&["smbd", "smb"]);
            s.geoclue_present = cmd_exists("geoclue")
                || std::path::Path::new("/usr/libexec/geoclue").exists()
                || std::path::Path::new(
                    "/usr/lib/geoclue-2.0/geoclue").exists();
        }
        _ => {}
    }
    s
}

/// Pages painted from HostSnap in v0.0.231.
fn host_snap_page(page: &str) -> bool {
    matches!(page, "storage" | "bluetooth" | "displays" | "sound"
        | "network" | "battery" | "users" | "date-time"
        | "printers" | "keyboard" | "mouse" | "general"
        | "privacy")
}

/// Async host-job completion, posted by the worker.
struct HostJobResult {
    action: String,
    what: String,
    result: Result<String, String>,
    /// Snap page to refresh after completion.
    refresh: Option<&'static str>,
    /// Slider jobs: status only on error.
    silent: bool,
    clear_wifi_pw: bool,
    /// Display change awaiting Keep/Revert.
    disp: Option<DispConfirm>,
}

/// A display change applied but not yet kept:
/// revert argv + display.toml tokens to save on Keep.
#[derive(Clone)]
struct DispConfirm {
    label: String,
    revert_label: String,
    revert_args: Vec<String>,
    save: Vec<(String, serde_json::Value)>,
    deadline: std::time::Instant,
}

/// Run a command feeding `input` on stdin (LUKS
/// passphrase: never in argv, never logged).
fn run_cmd_stdin(cmd: &str, args: &[&str], input: &str)
    -> Result<String, String>
{
    use std::io::Write;
    let mut child = std::process::Command::new(cmd).args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("{} not available: {}", cmd, e))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input.as_bytes());
    }
    let o = child.wait_with_output()
        .map_err(|e| format!("{} failed: {}", cmd, e))?;
    if o.status.success() {
        Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
    } else {
        let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
        Err(format!("{} failed ({}): {}", cmd,
            o.status.code().map(|c| c.to_string())
                .unwrap_or_else(|| "?".into()),
            collapse_status(&err).chars().take(180).collect::<String>()))
    }
}

/// Filesystem label tool argv (via pkexec) per fs.
/// None = no supported tool for this filesystem.
/// Pure given tool availability.
fn label_tool_argv(fs: &str, dev: &str, label: &str,
                   exists: &dyn Fn(&str) -> bool)
    -> Option<Vec<String>>
{
    let argv: Vec<String> = match fs {
        "ext2" | "ext3" | "ext4" if exists("e2label") =>
            vec!["e2label".into(), dev.into(), label.into()],
        "xfs" if exists("xfs_admin") =>
            vec!["xfs_admin".into(), "-L".into(), label.into(), dev.into()],
        "btrfs" if exists("btrfs") =>
            vec!["btrfs".into(), "filesystem".into(), "label".into(),
                 dev.into(), label.into()],
        "vfat" if exists("fatlabel") =>
            vec!["fatlabel".into(), dev.into(), label.into()],
        "ntfs" if exists("ntfslabel") =>
            vec!["ntfslabel".into(), dev.into(), label.into()],
        _ => return None,
    };
    Some(argv)
}

/// Read-only filesystem check argv (via pkexec).
/// Never repairs. Pure given tool availability.
fn fsck_argv(fs: &str, dev: &str, exists: &dyn Fn(&str) -> bool)
    -> Option<Vec<String>>
{
    match fs {
        "ext2" | "ext3" | "ext4" if exists("e2fsck") =>
            Some(vec!["e2fsck".into(), "-n".into(), dev.into()]),
        "vfat" if exists("fsck.fat") =>
            Some(vec!["fsck.fat".into(), "-n".into(), dev.into()]),
        "xfs" if exists("xfs_repair") =>
            Some(vec!["xfs_repair".into(), "-n".into(), dev.into()]),
        "btrfs" if exists("btrfs") =>
            Some(vec!["btrfs".into(), "check".into(),
                      "--readonly".into(), dev.into()]),
        _ => None,
    }
}

/// Grow-filesystem-to-fill-partition argv (via
/// pkexec; btrfs/xfs grow online on the mountpoint,
/// ext grows on the device). Pure.
fn grow_argv(fs: &str, dev: &str, mount: &str)
    -> Option<Vec<String>>
{
    match fs {
        "ext2" | "ext3" | "ext4" =>
            Some(vec!["resize2fs".into(), dev.into()]),
        "btrfs" if !mount.is_empty() =>
            Some(vec!["btrfs".into(), "filesystem".into(),
                      "resize".into(), "max".into(), mount.into()]),
        "xfs" if !mount.is_empty() =>
            Some(vec!["xfs_growfs".into(), mount.into()]),
        _ => None,
    }
}

/// Label validity: printable, no slash, length cap
/// per filesystem family. Pure.
fn valid_volume_label(fs: &str, label: &str) -> bool {
    let max = match fs {
        "vfat" => 11,
        "ext2" | "ext3" | "ext4" => 16,
        "xfs" => 12,
        _ => 32,
    };
    !label.is_empty() && label.chars().count() <= max
        && label.chars().all(|c| !c.is_control() && c != '/')
}



/// Wallpaper grid tiles in section order: Recents,
/// Built-in, Your Pictures, Colours & Gradients. Shared
/// by paint and dispatch so wp:sel:<idx> can never drift.
/// 0.1.3: classified by provenance, not by name — files
/// in config_dir/wallpapers are Your Pictures, shipped
/// (/usr/share/markhor/wallpapers) and repo-asset files
/// are Built-in with the Aurora pair first when present.
/// Before this, every non-Aurora file was labelled Your
/// Pictures (so the six shipped logo wallpapers would
/// have claimed to be the user's) and the Aurora pair
/// was pushed unconditionally, a ghost tile if missing.
/// A user file shadowing a built-in name appears once,
/// under Your Pictures, and is never touched.
fn wp_tiles(store: &markhor_theme::wallpaper::Store) -> Vec<(&'static str, markhor_theme::wallpaper::Spec)> {
    use markhor_theme::wallpaper::Spec;
    let mut out: Vec<(&'static str, Spec)> = Vec::new();
    for spec in &store.recents {
        out.push(("Recents", spec.clone()));
    }
    let (yours, builtin) = markhor_theme::wallpaper::wallpaper_files_by_provenance();
    for f in &builtin {
        out.push(("Built-in", Spec::image(f)));
    }
    for f in &yours {
        out.push(("Your Pictures", Spec::image(f)));
    }
    for (_, hex) in markhor_theme::wallpaper::SOLIDS {
        out.push(("Colours & Gradients", Spec::solid(hex)));
    }
    for (_, from, to, angle) in markhor_theme::wallpaper::GRADIENTS {
        out.push(("Colours & Gradients", Spec::gradient(from, to, *angle)));
    }
    out
}

impl Settings {
    /// Layout-aware key decode for EVERY Settings field
    /// (server keymap: AZERTY, AltGr, dead keys, Latin-1
    /// and Unicode keysyms), evdev only when unmapped.
    /// Was: modals only; host fields typed QWERTY.
    fn key_decode(&mut self, detail: u8, state: u16)
        -> Option<markhor_appkit::Key> {
        if self.keymap.is_none() {
            self.keymap = markhor_appkit::Keymap::load(&self.conn);
        }
        match &self.keymap {
            Some(km) => km.decode(detail, state),
            None => markhor_appkit::decode_key(detail, state),
        }
    }

    fn visible_page_count(&self) -> usize {
        let q = self.search.to_lowercase();
        PAGES.iter()
            .filter(|(id, label, _)| page_matches(id, label, &q))
            .count()
    }

    /// v0.0.235: effective (responsive) sidebar width
    /// for the current window width; see
    /// responsive_sidebar_w.
    fn eff_sidebar_w(&self, m: &markhor_theme::Metrics) -> i32 {
        responsive_sidebar_w(self.w, self.sidebar_w,
            sidebar_label_need(m, self.sidebar_label_w), m).0
    }
    fn sidebar_rail(&self, m: &markhor_theme::Metrics) -> bool {
        responsive_sidebar_w(self.w, self.sidebar_w,
            sidebar_label_need(m, self.sidebar_label_w), m).1
    }

    fn scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.sb_drag.is_some()
                    || self.last_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.70 sidebar scrollbar press: thumb press drags
    /// (grab offset preserved, no jump), track click
    /// pages/jumps per scrollbar_click, only while shown,
    /// checked before the sidebar row hits and before the
    /// divider drag. The hit strip ends at the divider
    /// grab zone (sidebar_w - divider_grab_half_width) so
    /// neither steal the other.
    fn sidebar_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        let m = self.theme.metrics.clone();
        if !self.scrollbar_shown(&m) {
            return false;
        }
        let Some(sb) = sidebar_scrollbar(
            self.eff_sidebar_w(&m), self.h, self.visible_page_count(), self.sidebar_scroll, &m)
        else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= self.eff_sidebar_w(&m) - m.divider_grab_half_width
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("SETTINGS_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.sidebar_scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.sidebar_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.sidebar_scroll = next;
            println!("SETTINGS_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    fn notif_scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.notif_sb_drag.is_some()
                    || self.last_notif_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.94 Notifications scrollbar press: thumb press
    /// drags (grab offset preserved, no jump), track click
    /// pages/jumps per scrollbar_click, only while shown
    /// and only on the Notifications page, checked before
    /// the switch hits so the gutter never toggles a switch.
    fn notif_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if self.page != "notifications" {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.notif_scrollbar_shown(&m) {
            return false;
        }
        let cx = self.eff_sidebar_w(&m) + 24;
        let cw = self.w - cx - 24;
        let total = seen_notify_apps().len();
        let Some(mut sb) = notif_scrollbar(cx, cw, self.h, total, self.notif_scroll, &self.theme.metrics)
        else {
            return false;
        };
        // v0.0.180: list geometry is content coords;
        // press/drag work in screen coords.
        let shift = content_viewport(self.w, self.h, self.eff_sidebar_w(&m), &m).offset
            - self.content_scroll;
        sb.track_y += shift;
        sb.thumb_y += shift;
        if x < sb.track_x - m.spacing_xs
            || x >= sb.track_x + 6 + m.spacing_xs
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_notif_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.notif_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("SETTINGS_NOTIF_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.notif_scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.notif_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.notif_scroll = next;
            println!("SETTINGS_NOTIF_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    fn content_scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        markhor_appkit::scrollbar_shown(
            &m.scrollbar_visibility,
            self.content_sb_drag.is_some(),
            self.last_content_scroll.elapsed().as_millis())
    }

    /// v0.0.224 content scrollbar press: thumb drags
    /// (grab offset preserved), track click pages/jumps
    /// per scrollbar_click, only while shown per
    /// scrollbar_visibility, checked before content hits
    /// so the gutter never activates a control under it.
    /// This was the owner's main defect: the thumb was
    /// painted (ignoring the visibility token) but no
    /// press/drag arm existed — wheel only.
    fn content_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        let m = self.theme.metrics.clone();
        if !self.content_scrollbar_shown(&m) {
            return false;
        }
        let Some(sb) = content_scrollbar(
            self.w, self.h, self.eff_sidebar_w(&m), self.content_scroll,
            self.content_h, &m)
        else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= sb.track_x + 6 + m.spacing_xs
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_content_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.content_sb_drag =
                Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("SETTINGS_CONTENT_SB_DRAG_BEGIN offset={} max={} grab={} thumb_y={} thumb_h={} track_x={} track_y={} track_h={}",
                self.content_scroll.clamp(0, sb.max_off), sb.max_off,
                y - sb.thumb_y, sb.thumb_y, sb.thumb_h,
                sb.track_x, sb.track_y, sb.track_h);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.content_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.content_scroll = next;
            println!("SETTINGS_CONTENT_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    fn metrics_override_set(&mut self, key: &str, value: serde_json::Value) {
        let path = markhor_core::config_file("metrics.toml");
        let mut cur = markhor_core::read_toml_json(&path);
        if let Some(obj) = cur.as_object_mut() {
            obj.insert(key.to_string(), value);
        }
        let _ = markhor_core::write_toml_json(&path, &cur);
    }

    fn cfg_set(&mut self, file: &str, key: &str, value: serde_json::Value) {
        let path = markhor_core::config_file(file);
        let mut cur = markhor_core::read_toml_json(&path);
        if let Some(obj) = cur.as_object_mut() {
            obj.insert(key.to_string(), value);
        }
        let _ = markhor_core::write_toml_json(&path, &cur);
    }

    /// Re-apply the Terminal profile from terminal.toml + live
    /// metrics (profile buttons and the menu-bar switch share
    /// this; v0.0.54).
    fn apply_terminal_from_config(&self) -> String {
        let tcfg = markhor_core::read_toml_json(&markhor_core::config_file("terminal.toml"));
        let prof = tcfg.get("profile").and_then(|v| v.as_str()).unwrap_or("pro").to_string();
        let blink = tcfg.get("cursor_blink").and_then(|v| v.as_bool()).unwrap_or(true);
        let pad = tcfg.get("padding_px").and_then(|v| v.as_i64()).unwrap_or(10) as i32;
        let show_menubar = tcfg.get("show_menubar").and_then(|v| v.as_bool()).unwrap_or(false);
        let mm = Theme::load().metrics();
        markhor_core::apply_terminal_profile(
            &prof,
            &markhor_core::terminal_font_family(),
            mm.font_size,
            mm.effective_translucency_alpha(),
            blink,
            pad,
            show_menubar,
        )
    }

    fn cfg_bool_toggle(&mut self, file: &str, key: &str, default: bool) -> bool {
        let cur = markhor_core::read_toml_json(&markhor_core::config_file(file))
            .get(key)
            .and_then(|v| v.as_bool())
            .unwrap_or(default);
        self.cfg_set(file, key, serde_json::json!(!cur));
        !cur
    }

    /// Desktop widgets (owner order 2026-12-17): Desktop &
    /// Dock switches and the Theme Editor chips both go
    /// through the shared markhor_core::widgets model, so the
    /// master switch, the selection and the defaults are the
    /// same ones markhor-widgets applies live from
    /// widgets.toml. A failed save says so instead of
    /// claiming a change the desktop never saw.
    fn widgets_save(&mut self, cfg: &markhor_core::widgets::WidgetsConfig) -> bool {
        match cfg.save() {
            Ok(()) => {
                println!(
                    "SETTINGS_WIDGETS enabled={} selected={} effective={}",
                    cfg.enabled,
                    cfg.selected.join(","),
                    cfg.effective().join(",")
                );
                true
            }
            Err(e) => {
                let e = e.to_string();
                self.status = markhor_core::names::error_friendly(
                    "Saving the desktop widget settings", &e);
                self.status_detail = e;
                false
            }
        }
    }

    fn widgets_toggle_enabled(&mut self) {
        let mut cfg = markhor_core::widgets::WidgetsConfig::load();
        let on = cfg.toggle_enabled();
        if !self.widgets_save(&cfg) {
            return;
        }
        self.status = if !on {
            "Desktop widgets off — your widget choices are kept".into()
        } else if cfg.selected.is_empty() {
            "Desktop widgets on — no widgets are selected yet".into()
        } else {
            format!(
                "Desktop widgets on ({})",
                cfg.selected
                    .iter()
                    .map(|k| markhor_core::widgets::label(k))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
    }

    fn widgets_toggle_kind(
        &mut self,
        kind: &str,
    ) -> Option<markhor_core::widgets::WidgetsConfig> {
        let mut cfg = markhor_core::widgets::WidgetsConfig::load();
        let on = cfg.toggle_kind(kind)?;
        if !self.widgets_save(&cfg) {
            return None;
        }
        let label = markhor_core::widgets::label(kind);
        self.status = if !on {
            format!("{} widget off", label)
        } else if cfg.enabled {
            format!("{} widget on", label)
        } else {
            // The choice is real and saved; say why no card
            // appeared instead of letting it read as dead.
            format!(
                "{} widget selected — turn on Show desktop widgets to see it",
                label
            )
        };
        Some(cfg)
    }

    fn lock_toml_set(&mut self, key: &str, value: serde_json::Value) {
        let path = markhor_core::config_file("lock.toml");
        let mut cur = markhor_core::read_toml_json(&path);
        if let Some(obj) = cur.as_object_mut() {
            obj.insert(key.to_string(), value);
        }
        let _ = markhor_core::write_toml_json(&path, &cur);
    }

    /// Retained scene (v0.0.40): background + sidebar surface +
    /// content card bands, a sidebar header/search node, one
    /// node per visible sidebar row, content row bands (the
    /// page painter clipped per band), a status node and a
    /// focus-ring overlay. Selection repaints the two sidebar
    /// rows + content bands; a toggle flip repaints only the
    /// bands intersecting its row strip + status; sidebar
    /// scrolling moves cached row rasters (only entering /
    /// newly-clipped edge rows repaint); search typing repaints
    /// header + affected rows; an unchanged frame paints and
    /// presents 0. Present is the changed-block diff, so
    /// presented pixels never exceed the old full present.
    /// Named delta: content/sidebar text is grayscale AA on
    /// transparent retained rasters (as panel menus v0.0.39).
    /// Settings has no hover state, so there is no hover node
    /// churn to partialise.
    fn te_state_string(&self) -> String {
        format!("{}|{}|{}|{:?}|{}",
            self.te_selected, self.te_hex, self.te_name,
            self.te_focus, self.te_snapshot.is_some())
    }

    fn draw(&mut self) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (w, h) = (self.w, self.h);
        // v0.0.160: bounded-lines geometry log (deduped).
        // v0.0.237: measure the longest sidebar page
        // label first — the effective sidebar grows to
        // fit it whole (responsive_sidebar_w).
        if let Ok(surf) = cairo::ImageSurface::create(cairo::Format::ARgb32, 1, 1) {
            if let Ok(ctx) = cairo::Context::new(&surf) {
                let key = (m.font_family.clone(), (m.font_size * 100.0) as i32);
                if self.sidebar_label_key != key {
                    self.sidebar_label_key = key;
                    self.sidebar_label_w = PAGES.iter()
                        .map(|(_, label, _)| markhor_render::text_size(
                            &ctx, &m.font_family, m.font_size,
                            markhor_render::Weight::Normal, label).0.ceil() as i32)
                        .max().unwrap_or(0);
                }
                self.log_settings_lines(&ctx, &m);
            }
        }
        let swd = self.eff_sidebar_w(&m);
        // v0.0.235 responsive layout log (deduped;
        // proof asserts geometry at narrow widths).
        {
            let (_, cw) = content_column(w, swd, &m);
            let line = format!(
                "SETTINGS_LAYOUT w={} sidebar_eff={} cw={} rail={}",
                w, swd, cw, self.sidebar_rail(&m) as i32);
            if line != self.layout_log {
                self.layout_log = line.clone();
                println!("{}", line);
            }
            // v0.0.237 sidebar label geometry log.
            let row = markhor_render::list_row_layout(
                &m, 0.0, 0.0, swd as f64, 28.0, true, 20.0);
            let line = format!(
                "SETTINGS_SIDEBAR w={} eff={} preferred={} label_w={} need={} label_avail={} rail={}",
                w, swd, self.sidebar_w, self.sidebar_label_w,
                sidebar_label_need(&m, self.sidebar_label_w),
                row.text_max_w.round() as i32,
                self.sidebar_rail(&m) as i32);
            if line != self.sidebar_log {
                self.sidebar_log = line.clone();
                println!("{}", line);
            }
        }
        let gen = self.theme.generation;
        if self.confirm_seen != self.confirm_action {
            self.confirm_seen = self.confirm_action.clone();
            if self.confirm_action.is_some() {
                self.content_scroll = 0;
                self.focused = Some("host:confirm-cancel".into());
                self.content_epoch = self.content_epoch.wrapping_add(1);
            } else if self.focused.as_deref()
                .map(|f| f.starts_with("host:confirm"))
                .unwrap_or(false)
            {
                self.focused = None;
            }
        }

        let q = self.search.to_lowercase();
        let visible: Vec<usize> = PAGES
            .iter()
            .enumerate()
            .filter(|(_, (id, label, _))| page_matches(id, label, &q))
            .map(|(i, _)| i)
            .collect();
        let max_scroll = (visible.len() as i32 * sidebar_row_pitch(&m) - (h - sidebar_list_top(&m) - 4)).max(0);
        self.sidebar_scroll = self.sidebar_scroll.clamp(0, max_scroll);
        // v0.0.180: content scroll clamp against the
        // card viewport (see content_viewport).
        let vp = content_viewport(w, h, swd, &m);
        let content_max = content_scroll_max(h, &m, self.content_h);
        self.content_scroll = self.content_scroll.clamp(0, content_max);
        {
            let sb = content_scrollbar(w, h, swd, self.content_scroll,
                                       self.content_h, &m);
            let line = format!(
                "SETTINGS_VIEWPORT card_x={} card_y={} card_w={} card_h={} offset={} scroll={} max={} pad={} page_top={} heading_y={} status_band={} sb_track_x={} sb_track_y={} sb_track_h={} sb_thumb_y={} sb_thumb_h={}",
                vp.card_x, vp.card_y, vp.card_w, vp.card_h, vp.offset,
                self.content_scroll, content_max, m.card_padding,
                page_top(&m), heading_y(&m), m.status_band_height,
                sb.map(|s| s.track_x).unwrap_or(0),
                sb.map(|s| s.track_y).unwrap_or(0),
                sb.map(|s| s.track_h).unwrap_or(0),
                sb.map(|s| s.thumb_y).unwrap_or(0),
                sb.map(|s| s.thumb_h).unwrap_or(0));
            if line != self.viewport_log {
                self.viewport_log = line.clone();
                println!("{}", line);
            }
        }

        // What repainted content wholesale since the last frame?
        let config_fp = config_fingerprint();
        let storage_hash = {
            let mut v = VersionBuilder::new();
            for line in &self.storage_cache {
                v.str(line);
            }
            v.finish()
        };
        // v0.1.4 stage 2: transitions detected from the
        // snapshot diff, so every navigation path (sidebar,
        // search, menu, modal Apply) animates the same way.
        let mut page_just_started = false;
        if let Some(prev) = &self.prev_snap {
            if prev.page != self.page {
                page_just_started = true;
                self.page_anim = Some(markhor_appkit::Entrance::new(&m, MotionKind::Page));
                self.switch_seen.clear();
                self.switch_anim = None;
            }
            if !(prev.modal_open || prev.panel_open) && (self.modal.is_some() || self.panel.is_some()) {
                self.modal_anim = Some(markhor_appkit::Entrance::named(
                    m.motion_ms(MotionKind::Popover), "settings-modal"));
            }
        }
        let (page_alpha, page_dy) = match &self.page_anim {
            Some(e) if m.animations_on() => {
                e.note_frame();
                (e.alpha(), e.offset(&m).round() as i32)
            }
            _ => (1.0, 0),
        };
        if self.page_anim.as_ref().map(|e| !e.active()).unwrap_or(false) {
            self.page_anim = None;
        }
        let modal_alpha = match &self.modal_anim {
            Some(e) if m.animations_on() => { e.note_frame(); e.alpha() }
            _ => 1.0,
        };
        if self.modal_anim.as_ref().map(|e| !e.active()).unwrap_or(false) {
            self.modal_anim = None;
        }
        if let Some((_, _, e, _, _)) = &self.switch_anim {
            if m.animations_on() { e.note_frame(); }
        }
        let pending = self.pending_dirty.take();
        let content_all = match &self.prev_snap {
            None => true,
            Some(prev) => {
                prev.page != self.page
                    || prev.generation != gen
                    || prev.capture != self.capture
                    || prev.update_status != self.update_status
                    || prev.storage_hash != storage_hash
                    || prev.notif_scroll != self.notif_scroll
                    || prev.wp_state != self.wp_state_string()
                    || prev.content_scroll != self.content_scroll
                    || prev.te_state != self.te_state_string()
                    || prev.host_epoch != self.host_epoch
                    || prev.modal_open != self.modal.is_some()
                    || prev.panel_open != self.panel.is_some()
                    || (prev.config_fp != config_fp && pending.is_none())
            }
        };
        if content_all {
            self.content_epoch = self.content_epoch.wrapping_add(1);
        }
        // Content row bands: one settings row pitch
        // (list_row_height + spacing_md tokens).
        let band_h = (m.list_row_height + m.spacing_md).max(1);
        let nbands = (((vp.card_h + band_h - 1) / band_h).max(1)) as usize;
        self.band_epochs.resize(nbands, 0);
        if let Some((dy, dh)) = pending {
            for i in 0..nbands {
                let by = vp.card_y + i as i32 * band_h;
                if by < dy + dh + m.spacing_sm && dy - m.spacing_sm < by + band_h {
                    self.band_epochs[i] = self.band_epochs[i].wrapping_add(1);
                }
            }
        }

        // Switch knob: repaint only its band per frame.
        if let Some((_, _, _, sy, sh2)) = self.switch_anim.clone() {
            let wy = sy + vp.offset - self.content_scroll;
            for i in 0..nbands {
                let by = vp.card_y + i as i32 * band_h;
                if by < wy + sh2 && wy < by + band_h {
                    self.band_epochs[i] = self.band_epochs[i].wrapping_add(1);
                }
            }
            if self.switch_anim.as_ref().map(|a| !a.2.active()).unwrap_or(false) {
                // Settled frame already dirtied above.
                self.switch_anim = None;
            }
        }
        // v0.0.212: modal open/closed is in every
        // node's version, so opening/closing the
        // overlay repaints the whole window once (no
        // scrim residue); navigating inside it only
        // repaints node 30.
        let modal_open = self.modal.is_some() || self.panel.is_some();
        let common = |extra: &dyn Fn(&mut VersionBuilder)| -> u64 {
            let mut v = VersionBuilder::new();
            v.u64(gen).str(&t.mode).bool(modal_open);
            extra(&mut v);
            v.finish()
        };
        let mut specs: Vec<NodeSpec> = Vec::new();
        specs.push(NodeSpec::new(1, Bounds::new(0, 0, w, h), common(&|_| {})));
        specs.push(NodeSpec::new(2, Bounds::new(0, 0, swd, h), common(&|_| {})));
        specs.push(NodeSpec::new(
            3,
            Bounds::new(vp.card_x, vp.card_y, vp.card_w, vp.card_h),
            common(&|_| {}),
        ));
        {
            let (search, search_c, focus) = (self.search.clone(), self.search_c, self.focus_search);
            specs.push(NodeSpec::new(
                10,
                Bounds::new(0, 0, swd, sidebar_list_top(&m)),
                common(&move |v: &mut VersionBuilder| {
                    v.str(&search).u64(search_c as u64).bool(focus);
                }),
            ));
        }
        if visible.is_empty() {
            specs.push(NodeSpec::new(11, Bounds::new(0, sidebar_list_top(&m), swd, 30), common(&|_| {})));
        }
        // Sidebar rows + their hits (old assembly order:
        // search field, sidebar rows, content controls).
        // v0.0.235: no search field on the icon rail
        // (it cannot fit; widening restores it).
        let mut side_hits: Vec<Hit> = if self.sidebar_rail(&m) {
            Vec::new()
        } else {
            vec![Hit {
                x: 12,
                y: sidebar_search_y(&self.theme.metrics),
                w: swd - 24,
                h: m.field_height,
                action: "field:search".into(),
            }]
        };
        self.frame_rows.clear();
        let mut y = sidebar_list_top(&m) - self.sidebar_scroll;
        let bubble_h = sidebar_bubble_h(&m);
        for &pi in &visible {
            let (id, label, color) = PAGES[pi];
            if y - 3 + bubble_h > sidebar_list_top(&m) - 3 && y - 3 < h {
                // Clip the row node to the sidebar viewport so a
                // cached raster moving under scroll never paints
                // over the header; the clip offset is hashed, so
                // only edge rows repaint while interior rows move.
                let top = (y - 3).max(sidebar_list_top(&m) - 3);
                let bottom = (y - 3 + bubble_h).min(h);
                if bottom > top {
                    let clip_top = top - (y - 3);
                    let selected = self.page == id;
                    let version = common(&move |v: &mut VersionBuilder| {
                        v.str(id).str(label).str(color).bool(selected).i32(clip_top);
                    });
                    let node_id = 1000 + pi as u64;
                    specs.push(NodeSpec::new(node_id, Bounds::new(0, top, swd, bottom - top), version));
                    self.frame_rows.push((node_id, pi, y, top));
                    let row = markhor_render::list_row_layout(&m, 0.0, (y - 3) as f64, swd as f64, bubble_h as f64, true, 20.0);
                    side_hits.push(Hit {
                        x: row.bubble_x as i32,
                        y: y - 3,
                        w: row.bubble_w as i32,
                        h: bubble_h,
                        action: format!("page:{}", id),
                    });
                }
            }
            y += sidebar_row_pitch(&m);
        }
        // v0.0.70 sidebar scrollbar thumb node: fingerprint
        // carries the shown state + offset, so it repaints /
        // moves exactly when either changes and an unchanged
        // frame stays cheap. Painted over the rows.
        self.frame_sb = sidebar_scrollbar(swd, h, visible.len(), self.sidebar_scroll, &self.theme.metrics);
        if let Some(sb) = self.frame_sb {
            let shown = self.scrollbar_shown(&m);
            let off = self.sidebar_scroll;
            specs.push(NodeSpec::new(
                12,
                Bounds::new(sb.track_x, sb.thumb_y, 6, sb.thumb_h),
                common(&move |v: &mut VersionBuilder| {
                    v.bool(shown).i32(off);
                }),
            ));
        }
        for i in 0..nbands {
            let by = vp.card_y + i as i32 * band_h;
            let bh = band_h.min(vp.card_y + vp.card_h - by).max(1);
            let (page, epoch, band_epoch) = (self.page.clone(), self.content_epoch, self.band_epochs[i]);
            // v0.0.180: scroll + viewport in the band
            // version explicitly — a band must never
            // reuse a raster painted at another offset
            // (duplicated/overlapping rows mid-scroll).
            let (scroll, off) = (self.content_scroll, vp.offset);
            let version = common(&move |v: &mut VersionBuilder| {
                v.str(&page).u64(epoch).u64(band_epoch).i32(scroll).i32(off).i32(by);
            });
            specs.push(NodeSpec::new(2000 + i as u64, Bounds::new(swd, by + page_dy, w - swd, bh), version).with_opacity(page_alpha));
        }
        // v0.0.153 content scrollbar thumb (node 13);
        // v0.0.224 drag/track wired + paint gated on
        // scrollbar_visibility like every other thumb
        // (was painted always, press fell through).
        if let Some(sb) = content_scrollbar(
            w, h, swd, self.content_scroll, self.content_h, &m) {
            let shown = self.content_scrollbar_shown(&m);
            let off = self.content_scroll;
            let cmax = sb.max_off;
            specs.push(NodeSpec::new(
                13,
                Bounds::new(sb.track_x, sb.thumb_y, 6, sb.thumb_h),
                common(&move |v: &mut VersionBuilder| {
                    v.bool(shown).i32(off).i32(cmax);
                }),
            ));
        }
        // v0.0.227 card-edge fade (audit D scroll
        // slicing): rows scrolling under the card's
        // top/bottom edge fade into the card surface
        // over spacing_md instead of slicing mid-glyph
        // against the hard border. Painted over the
        // content bands, under scrollbar/status/modal;
        // only the edge(s) with hidden content fade.
        {
            let (scroll, cmax) = (self.content_scroll, content_max);
            specs.push(NodeSpec::new(
                14,
                Bounds::new(vp.card_x, vp.card_y, vp.card_w, vp.card_h),
                common(&move |v: &mut VersionBuilder| {
                    v.i32(scroll).i32(cmax);
                }),
            ));
        }
        {
            let status = self.status.clone();
            specs.push(NodeSpec::new(
                20,
                Bounds::new(swd, h - status_band_h(&m).max(0),
                            w - swd, status_band_h(&m).max(0)),
                common(&move |v: &mut VersionBuilder| {
                    v.str(&status);
                }),
            ));
        }
        // Focus-ring overlay; rect from the hits assembled so
        // far (previous content hits — Tab does not relayout).
        self.hits = side_hits.clone();
        self.hits.extend(self.content_hits.iter().cloned());
        {
            let focused = self.focused.clone();
            let rect = focused.as_ref().and_then(|fa| {
                self.hits.iter().rev().find(|hh| &hh.action == fa).map(|hh| (hh.x, hh.y, hh.w, hh.h))
            });
            let version = common(&move |v: &mut VersionBuilder| {
                v.str(focused.as_deref().unwrap_or(""));
                match rect {
                    Some((x, y, w2, h2)) => {
                        v.i32(x).i32(y).i32(w2).i32(h2);
                    }
                    None => {
                        v.i32(-1);
                    }
                }
            });
            specs.push(NodeSpec::new(21, Bounds::new(0, 0, w, h), version));
        }
        // v0.0.212 selection modal overlay: painted
        // last, version hashes the whole modal state
        // so highlight/filter/scroll/path changes
        // repaint exactly this node.
        if let Some(modal) = &self.modal {
            let sig = format!("{}|{}|{}|{}|{}|{}",
                modal.kind.log_id(), modal.sel, modal.scroll,
                modal.filter,
                modal.current, modal_scrollbar_shown(modal, &m));
            let version = common(&move |v: &mut VersionBuilder| {
                v.str(&sig);
            });
            specs.push(NodeSpec::new(30, Bounds::new(0, 0, w, h), version).with_opacity(modal_alpha));
        }
        // v0.0.229 open panel overlay (node 31, painted
        // after the modal; only one overlay at a time).
        if let Some(panel) = &self.panel {
            let sig = panel.log_line(w, h, &m);
            let version = common(&move |v: &mut VersionBuilder| {
                v.str(&sig);
            });
            specs.push(NodeSpec::new(31, Bounds::new(0, 0, w, h), version).with_opacity(modal_alpha));
        }

        self.content_painted = false;
        let mut scene = std::mem::take(&mut self.scene);
        scene.frame_present_changed_begin();
        let mut stats = scene.frame_to_surface(w, h, &specs, &mut |id, ctx, nw, nh| {
            self.paint_node(id, ctx, nw, nh, &m, &t);
        });
        scene.frame_present_changed_finish(&self.conn, self.win, w, h, m.repaint_block_px, &mut stats);
        self.scene = scene;
        // The new page's bands rasterise on this first frame;
        // the transition clock starts when it lands.
        if page_just_started {
            if let Some(e) = &mut self.page_anim { e.restart(); }
        }
        // Reassemble hits with any refreshed content hits.
        self.hits = side_hits;
        self.hits.extend(self.content_hits.iter().cloned());
        self.prev_snap = Some(Snap {
            page: self.page.clone(),
            capture: self.capture.clone(),
            update_status: self.update_status.clone(),
            storage_hash,
            generation: gen,
            config_fp,
            notif_scroll: self.notif_scroll,
            wp_state: self.wp_state_string(),
            content_scroll: self.content_scroll,
            te_state: self.te_state_string(),
            host_epoch: self.host_epoch,
            modal_open: self.modal.is_some(),
            panel_open: self.panel.is_some(),
        });
    }

    fn paint_node(&mut self, id: u64, ctx: &cairo::Context, nw: i32, nh: i32, m: &markhor_theme::Metrics, t: &Theme) {
        match id {
            1 => {
                markhor_render::set(ctx, t.colors.c(&t.colors.background));
                ctx.rectangle(0.0, 0.0, nw as f64, nh as f64);
                let _ = ctx.fill();
            }
            2 => {
                markhor_render::set(ctx, t.colors.c(&t.colors.surface).with_alpha(0.65));
                ctx.rectangle(0.0, 0.0, nw as f64, nh as f64);
                let _ = ctx.fill();
                markhor_render::set(ctx, t.colors.c(&t.colors.border).with_alpha(0.7));
                ctx.rectangle(nw as f64 - 1.0, 0.0, 1.0, nh as f64);
                let _ = ctx.fill();
            }
            3 => {
                markhor_render::fill_rounded(ctx, 0.0, 0.0, nw as f64, nh as f64, m.card_radius, t.colors.c(&t.colors.surface));
                markhor_render::stroke_rounded(ctx, 0.0, 0.0, nw as f64, nh as f64, m.card_radius, t.colors.c(&t.colors.border).with_alpha(m.grouped_separator_alpha), 1.0);
            }
            10 => {
                if self.sidebar_rail(m) {
                    // v0.0.235 rail header: centred search
                    // glyph only (heading/field hidden).
                    let _ = self.glyphs.draw(ctx, "lucide:search",
                        (nw as f64 - 16.0) / 2.0, 42.0, 16.0,
                        t.colors.c(&t.colors.text_secondary));
                } else {
                    markhor_render::draw_text_box(ctx, 16.0, 14.0, (nw - 16 - m.spacing_lg).max(0) as f64, &m.font_family, m.heading_font_size, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), "Settings", false);
                    let mut hits_tmp = markhor_appkit::Hits::default();
                    let search = self.search.clone();
                    markhor_appkit::text_field(ctx, &mut hits_tmp, 12, sidebar_search_y(m), nw - 24, &search, self.search_c, self.focus_search, "Search", "field:search", m, t);
                }
            }
            11 => {
                markhor_render::draw_text_box(ctx, 16.0, 8.0, (nw - 16 - m.spacing_lg).max(0) as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "No settings found", false);
            }
            12 => {
                // v0.0.70 sidebar scrollbar thumb (shared
                // geometry with the press hit-test).
                if self.scrollbar_shown(m) {
                    if let Some(sb) = self.frame_sb {
                        markhor_render::fill_rounded(ctx, 0.0, 0.0, 6.0, sb.thumb_h as f64, m.radius_xs, t.colors.c(&t.colors.text_secondary).with_alpha(0.7));
                    }
                }
            }
            13 => {
                if self.content_scrollbar_shown(m) {
                    markhor_render::fill_rounded(ctx, 0.0, 0.0, 6.0, nh as f64, m.radius_xs, t.colors.c(&t.colors.text_secondary).with_alpha(0.7));
                }
            }
            14 => {
                // Card-edge fade (see node 14 spec).
                let vp = content_viewport(self.w, self.h,
                                          self.eff_sidebar_w(m), m);
                let cmax = content_scroll_max(self.h, m,
                                              self.content_h);
                let fade = m.spacing_md.max(0) as f64;
                let surf = t.colors.c(&t.colors.surface);
                if self.content_scroll > 0 && fade > 0.0 {
                    let g = cairo::LinearGradient::new(
                        0.0, 0.0, 0.0, fade);
                    g.add_color_stop_rgba(0.0, surf.0, surf.1,
                                          surf.2, 1.0);
                    g.add_color_stop_rgba(1.0, surf.0, surf.1,
                                          surf.2, 0.0);
                    let _ = ctx.set_source(&g);
                    ctx.rectangle(0.0, 0.0, nw as f64, fade);
                    let _ = ctx.fill();
                }
                if self.content_scroll < cmax && fade > 0.0 {
                    let y0 = nh as f64 - fade;
                    let g = cairo::LinearGradient::new(
                        0.0, y0, 0.0, nh as f64);
                    g.add_color_stop_rgba(0.0, surf.0, surf.1,
                                          surf.2, 0.0);
                    g.add_color_stop_rgba(1.0, surf.0, surf.1,
                                          surf.2, 1.0);
                    let _ = ctx.set_source(&g);
                    ctx.rectangle(0.0, y0, nw as f64, fade);
                    let _ = ctx.fill();
                }
                let _ = vp;
            }
            20 => {
                if !self.status.is_empty() {
                    // v0.0.227: ONE ellipsised line centred
                    // in the status band, whitespace
                    // collapsed — a long/multi-line backend
                    // error can never clip above/below the
                    // band (owner Language screenshot).
                    // Full text stays in self.status for
                    // Copy Status. Text x = content edge
                    // family (content_edge_padding +
                    // spacing_xs = 24 default, exact).
                    let shown = collapse_status(&self.status);
                    let tx = (m.content_edge_padding.max(0)
                        + m.spacing_xs.max(0)) as f64;
                    let status_lines = if m.font_size > 13.0 { 2 } else { 1 };
                    let (_, used_lines, _) =
                        markhor_render::wrapped_text_height(ctx,
                            (nw as f64 - tx - m.spacing_xl as f64).max(0.0),
                            &m.font_family, m.small_font_size,
                            markhor_render::Weight::Normal, &shown,
                            status_lines);
                    markhor_render::draw_text_multiline(ctx, tx,
                        (nh as f64
                            - used_lines.max(1) as f64
                                * markhor_render::line_height(m, m.small_font_size))
                            / 2.0,
                        (nw as f64 - tx - m.spacing_xl as f64).max(0.0),
                        &m.font_family, m.small_font_size,
                        markhor_render::Weight::Normal,
                        t.colors.c(&t.colors.text_secondary),
                        &shown, status_lines, false);
                }
            }
            21 => {
                if let Some(fa) = self.focused.clone() {
                    if let Some(hit) = self.hits.iter().rev().find(|hh| hh.action == fa).cloned() {
                        let i = m.focus_ring_inset as f64;
                        markhor_render::stroke_rounded(ctx, hit.x as f64 - i, hit.y as f64 - i, hit.w as f64 + 2.0 * i, hit.h as f64 + 2.0 * i, m.control_radius + i, t.colors.c(&t.colors.accent), m.focus_ring_width);
                    }
                }
            }
            30 => {
                // v0.0.212 selection modal overlay.
                let mut fo = cairo::FontOptions::new().unwrap();
                fo.set_antialias(cairo::Antialias::Gray);
                ctx.set_font_options(&fo);
                self.paint_modal(ctx, m, t);
            }
            31 => {
                let mut fo = cairo::FontOptions::new().unwrap();
                fo.set_antialias(cairo::Antialias::Gray);
                ctx.set_font_options(&fo);
                if let Some(panel) = &mut self.panel {
                    let (w, h) = (self.w, self.h);
                    panel.paint(ctx, w, h, m, t);
                }
            }
            1000..=1999 => {
                let Some(&(_, pi, y, top)) = self.frame_rows.iter().find(|(nid, _, _, _)| *nid == id) else { return };
                let (pid, label, color) = PAGES[pi];
                let mut fo = cairo::FontOptions::new().unwrap();
                fo.set_antialias(cairo::Antialias::Gray);
                ctx.set_font_options(&fo);
                ctx.translate(0.0, -(top as f64));
                // v0.0.31 shared row layout (see git history).
                let row = markhor_render::list_row_layout(m, 0.0, (y - 3) as f64, nw as f64, sidebar_bubble_h(m) as f64, true, 20.0);
                // Selected row carries the page label, so the
                // filled pair SOLID: raw accent at 0.85 alpha
                // over the sidebar + white text failed WCAG
                // (white on raw #0a84ff alone is 3.65:1, and
                // the alpha lightened it further in light mode).
                let (sel_fill, sel_ink) = t.colors.accent_pair();
                if self.page == pid {
                    markhor_render::draw_selection_bubble(ctx, row.bubble_x, row.bubble_y, row.bubble_w, row.bubble_h, m.selection_radius, sel_fill);
                }
                // v0.0.235 rail: icon centred, label
                // hidden (bubble/hit unchanged).
                let rail = self.sidebar_rail(m);
                let icon_x = if rail {
                    (nw as f64 - 20.0) / 2.0
                } else { row.icon_x };
                markhor_render::fill_rounded(ctx, icon_x, row.icon_y, 20.0, 20.0, m.radius_sm, Rgba::rgb(color));
                if let Some(g) = page_glyph(pid) {
                    if !self.glyphs.draw(ctx, g, icon_x + 3.5, row.icon_y + 3.5, 13.0, Rgba(1.0, 1.0, 1.0, 1.0))
                        && self.glyph_warned.insert(g)
                    {
                        markhor_core::log("markhor-settings", &format!("SETTINGS_GLYPH_MISSING page={} glyph={}", pid, g));
                    }
                }
                if !rail {
                    let col = if self.page == pid { sel_ink } else { t.colors.c(&t.colors.text) };
                    markhor_render::draw_text_box_vcenter(ctx, row.text_x, row.bubble_y, row.text_max_w.max(40.0), row.bubble_h, &m.font_family, m.font_size, markhor_render::Weight::Normal, col, label, false);
                }
            }
            2000.. => {
                // Content row band: run the page painter clipped
                // to this band. The first band painted this frame
                // refreshes the content hit rects (the painter
                // pushes them); later bands discard theirs.
                let swd = self.eff_sidebar_w(m);
                // v0.0.180: bands tile the card viewport;
                // the node clip (nw x nh at the band's
                // card-relative position) is the scroll
                // clip — nothing paints above/below the
                // card or under the status band.
                let vp = content_viewport(self.w, self.h, swd, m);
                let by = vp.card_y
                    + (id - 2000) as i32 * (m.list_row_height + m.spacing_md).max(1);
                ctx.rectangle(0.0, 0.0, nw as f64, nh as f64);
                ctx.clip();
                ctx.translate(-(swd as f64),
                    -((by + self.content_scroll - vp.offset) as f64));
                let mut fo = cairo::FontOptions::new().unwrap();
                fo.set_antialias(cairo::Antialias::Gray);
                ctx.set_font_options(&fo);
                // This band in content coords (the translate
                // above, inverted): painters may skip work
                // wholly outside it.
                self.paint_band = Some((by + self.content_scroll - vp.offset,
                                        by + self.content_scroll - vp.offset + nh));
                let first = !self.content_painted;
                self.content_painted = true;
                if first {
                    self.content_bottom = 0;
                }
                let saved = std::mem::take(&mut self.hits);
                let (cx, cw) = content_column(self.w, swd, m);
                let page_id = self.page.clone();
                match page_id.as_str() {
                    "appearance" => self.page_appearance(ctx, cx, cw, m, t),
                    "theme-editor" => self.page_theme_editor(ctx, cx, cw, m, t),
                    "keyboard" => self.page_keyboard(ctx, cx, cw, m, t),
                    "about" => self.page_about(ctx, cx, cw, m, t),
                    other => {
                        let other = other.to_string();
                        self.page_placeholder(ctx, cx, cw, m, t, &other)
                    }
                }
                self.paint_band = None;
                if first {
                    // v0.0.231: host-control geometry log
                    // (proof clicks; unclamped window
                    // centres so below-fold controls can
                    // be scrolled into view).
                    if true { // v0.0.232: geometry log on all pages
                        for hit in &self.hits {
                            // v0.0.232: every control's geometry
                            // (proof clicks on thin pages too).
                            if true {
                                let centre = (
                                    hit.x + hit.w / 2,
                                    hit.y + hit.h / 2
                                        + vp.offset - self.content_scroll);
                                if self.host_geom_last.get(&hit.action)
                                    != Some(&centre)
                                {
                                    self.host_geom_last.insert(
                                        hit.action.clone(), centre);
                                    println!(
                                        "SETTINGS_HOST_GEOM page={} action={} cx={} cy={}",
                                        page_id, hit.action,
                                        centre.0, centre.1);
                                    use std::io::Write;
                                    let _ = std::io::stdout().flush();
                                }
                            }
                        }
                    }
                    let mut hits = std::mem::take(&mut self.hits);
                    self.content_h = hits.iter().map(|hh| hh.y + hh.h).max()
                        .unwrap_or(0).max(self.content_bottom) + m.spacing_lg;
                    // Hits follow paint (offset - scroll)
                    // and clamp to the card viewport: a
                    // row scrolled out of the card can
                    // never steal a click above/below it.
                    let mut clamped = Vec::with_capacity(hits.len());
                    for mut hh in hits {
                        hh.y += vp.offset - self.content_scroll;
                        let top = hh.y.max(vp.card_y);
                        let bottom = (hh.y + hh.h).min(vp.card_y + vp.card_h);
                        if bottom > top {
                            hh.h = bottom - top;
                            hh.y = top;
                            clamped.push(hh);
                        }
                    }
                    self.content_hits = clamped;
                } else {
                    self.hits.clear();
                }
                self.hits = saved;
            }
            _ => {}
        }
    }

    /// v0.0.160: the bounded-lines geometry for the
    /// current window/metrics, canonical labels
    /// measured live (see settings_lines_geometry).
    fn lines_geometry(&self, ctx: &cairo::Context, m: &markhor_theme::Metrics) -> SettingsLines {
        let meas = |text: &str| -> i32 {
            markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, text).0.ceil() as i32
        };
        settings_lines_geometry(content_column(self.w, self.eff_sidebar_w(m), m).1,
            self.eff_sidebar_w(m), m.spacing_sm, m.spacing_lg,
            m.spacing_xl, m.label_control_gap,
            meas("Mac-style icons for Linux apps")
                .max(meas("GTK apps follow Markhor theme")),
            meas("Comfortable row height"),
            meas("Screenshot (full screen)"),
            meas("Press a key\u{2026}") + 2 * m.row_padding_x.max(0),
            meas("Mission Deck"),
            meas("Part of the Markhor desktop environment."),
            m.font_size, m.line_height_factor)
    }

    /// v0.0.160: log the bounded-lines geometry with
    /// every canonical line measured (incl. lines this
    /// page cannot show), for the proof.
    fn log_settings_lines(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics) {
        let lines = self.lines_geometry(ctx, m);
        let meas = |size: f64, weight: markhor_render::Weight, text: &str| -> i32 {
            markhor_render::text_size(ctx, &m.font_family, size, weight, text).0.round() as i32
        };
        // v0.0.161: wrapped line counts for the
        // full-width standalone/note lines in cw.
        let cw = lines.content_max.round() as i32;
        let wlines = |size: f64, text: &str| -> i32 {
            self.wrap_extra(ctx, cw, size, m, text).0
        };
        // v0.0.162: Auto-hide stepper + Scrolling
        // segmented rows, recomputed with the same
        // pure layout painting uses (paint cw).
        let pcw = cw; // the real paint column, as above
        let ink = |text: &str| -> i32 {
            markhor_render::text_size(ctx, &m.font_family, m.font_size,
                markhor_render::Weight::Normal, text).0.ceil() as i32
        };
        let (ah_start, ah_value_off, ah_value_max, ah_plus_off, ah_end) =
            autohide_layout(pcw, ink("Auto-hide delay"), ink("2.00 s"),
                m.spacing_xs, m.spacing_sm, m.label_control_gap);
        let seg = |label: &str, btns: &[(&str, i32)]| -> SegmentedLayout {
            let defaults: Vec<i32> = btns.iter().map(|b| b.1).collect();
            let needs: Vec<i32> = btns.iter()
                .map(|b| ink(b.0) + 2 * m.spacing_xs.max(0)).collect();
            segmented_layout(pcw, 200, ink(label), &defaults, &needs,
                             m.spacing_sm, m.label_control_gap)
        };
        let seg_dir = seg("Scroll direction",
            &[("Natural", 110), ("Traditional", 110)]);
        let seg_bars = seg("Scroll bars",
            &[("Always", 90), ("Automatic", 100), ("When scrolling", 130)]);
        let seg_click = seg("Click in scroll bar",
            &[("Jump to page", 130), ("Jump to position", 150)]);
        let seg_min_slack = seg_dir.min_slack.min(seg_bars.min_slack)
            .min(seg_click.min_slack);
        let seg_end_max = seg_dir.end_off.max(seg_bars.end_off)
            .max(seg_click.end_off);
        let seg_rows = seg_dir.rows + seg_bars.rows + seg_click.rows;
        let log = format!(
            "font_size_x10={} w={} sidebar_w={} sidebar_max={} title_w={} nofound_w={} content_max={} heading_w={} rowlong_w={} group_w={} switch_off={} switch_label_max={} switch_w={} slider_track_off={} slider_label_max={} slider_w={} shortcut_cols={} shortcut_col_w={} shortcut_label_max={} shortcut_label_w={} shortcut_btn_w={} shortcut_btn_off={} shortcut_pitch={} duration_value_off={} duration_label_max={} duration_label_w={} duration_value_max={} duration_value_w={} note1_w={} note2_w={} about_w={} nothing_w={} footer_max={} footer_w={} kb_off={} mouse_off={} lock_off={} saver_off={} note1_lines={} note2_lines={} about_lines={} position_lines={} launchpad_lines={} hotcorners_lines={} pointer_lines={} tenote_lines={} wrap_line_h={} autohide_start={} autohide_value_off={} autohide_value_w={} autohide_value_max={} autohide_plus_off={} autohide_end={} seg_dir_start={} seg_dir_end={} seg_bars_start={} seg_bars_end={} seg_click_start={} seg_click_end={} seg_end_max={} seg_rows={} seg_min_slack={} seg_trad_w={} seg_trad_btn={} seg_when_w={} seg_when_btn={} seg_jumppos_w={} seg_jumppos_btn={}",
            (m.font_size * 10.0).round() as i32, self.w, self.eff_sidebar_w(m),
            lines.sidebar_max.round() as i32,
            meas(m.heading_font_size, markhor_render::Weight::Bold, "Settings"),
            meas(m.font_size, markhor_render::Weight::Normal, "No settings found"),
            lines.content_max.round() as i32,
            meas(m.title_font_size, markhor_render::Weight::Bold, "Theme Editor"),
            meas(m.font_size, markhor_render::Weight::Normal, "Position: Bottom only for now — drag the Dock's top edge to resize it"),
            meas(m.small_font_size, markhor_render::Weight::Semibold, "Panels & sidebars"),
            lines.switch_off, lines.switch_label_max.round() as i32,
            meas(m.font_size, markhor_render::Weight::Normal, "Mac-style icons for Linux apps")
                .max(meas(m.font_size, markhor_render::Weight::Normal, "GTK apps follow Markhor theme")),
            lines.slider_track_off, lines.slider_label_max.round() as i32,
            meas(m.font_size, markhor_render::Weight::Normal, "Comfortable row height"),
            lines.shortcut_cols, lines.shortcut_col_w,
            lines.shortcut_label_max.round() as i32,
            meas(m.font_size, markhor_render::Weight::Normal, "Screenshot (full screen)"),
            lines.shortcut_btn_w, lines.shortcut_btn_off, lines.shortcut_pitch,
            lines.duration_value_off, lines.duration_label_max.round() as i32,
            meas(m.font_size, markhor_render::Weight::Normal, "Mission Deck"),
            lines.duration_value_max.round() as i32,
            meas(m.font_size, markhor_render::Weight::Semibold, "300 ms"),
            meas(m.font_size, markhor_render::Weight::Normal, "Defaults follow macOS where X11 allows: Cmd maps to Ctrl"),
            meas(m.font_size, markhor_render::Weight::Normal, "(Moonlight, Places, screenshots) and to Super for Markpad."),
            meas(m.font_size, markhor_render::Weight::Normal, "A macOS-inspired desktop environment for Linux (X11)."),
            meas(m.font_size, markhor_render::Weight::Normal, "Nothing here yet."),
            lines.about_footer_max.round() as i32,
            meas(m.font_size, markhor_render::Weight::Normal, "Part of the Markhor desktop environment."),
            control_col_off(ctx, &["Key repeat delay (ms)", "Key repeat rate (/s)"], 200, m),
            control_col_off(ctx, &["Pointer speed", "Double-click interval (ms)", "Window resize grab (px)"], 240, m),
            control_col_off(ctx, &["Lock after idle", "Screen saver after idle"], 200, m),
            control_col_off(ctx, &["Start screen saver after idle"], 300, m),
            wlines(m.font_size, "Defaults follow macOS where X11 allows: Cmd maps to Ctrl"),
            wlines(m.font_size, "(Moonlight, Places, screenshots) and to Super for Markpad."),
            wlines(m.font_size, "A macOS-inspired desktop environment for Linux (X11)."),
            wlines(m.font_size, "Position: Bottom only for now — drag the Dock's top edge to resize it"),
            wlines(m.font_size, "Markpad pages follow the wheel, the page dots and drags. Settings scrolls in steps; smooth scrolling applies in apps that animate their own scrolling."),
            wlines(m.font_size, "Hot Edges (move the pointer into a corner)"),
            wlines(m.font_size, "Pointer speed applies via xset; the rest is live."),
            wlines(m.small_font_size, "Every change applies live. Revert undoes this session\u{2019}s edits."),
            markhor_render::line_height(m, m.font_size).ceil() as i32,
            ah_start, ah_value_off, ink("2.00 s"), ah_value_max,
            ah_plus_off, ah_end,
            seg_dir.start_off, seg_dir.end_off,
            seg_bars.start_off, seg_bars.end_off,
            seg_click.start_off, seg_click.end_off,
            seg_end_max, seg_rows, seg_min_slack,
            ink("Traditional"), seg_dir.cells[1].2,
            ink("When scrolling"), seg_bars.cells[2].2,
            ink("Jump to position"), seg_click.cells[1].2);
        if !self.lines_log.contains(&log) {
            println!("SETTINGS_LINES {}", log);
            self.lines_log.push(log);
        }
    }

    fn heading(&mut self, ctx: &cairo::Context, x: i32, y: i32, m: &markhor_theme::Metrics, t: &Theme, text: &str) {
        // v0.0.160: bounded to the content edge (was
        // unbounded; a long page title at larger text
        // sizes ran past the window edge).
        let max_w = (self.w - m.spacing_xl - x).max(0) as f64;
        // At font_size 17 the title line (24) ink
        // overlapped the first grouped row (top 48);
        // the heading sits higher instead (y default).
        // v0.0.227: bound is the scaffold first row
        // (page_top), was a literal 48 from when the
        // first grouped row sat at 48.
        let hy = if y <= 24 {
            (page_top(m)
                - (m.title_font_size * m.line_height_factor).ceil() as i32
                - m.spacing_xs).clamp(8, y)
        } else { y };
        markhor_render::draw_text_box(ctx, x as f64, hy as f64, max_w, &m.font_family, m.title_font_size, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), text, false);
    }

    fn row_label(&mut self, ctx: &cairo::Context, x: i32, y: i32, m: &markhor_theme::Metrics, t: &Theme, text: &str) {
        // v0.0.160: bounded to the content edge.
        let max_w = (self.w - m.spacing_xl - x).max(0) as f64;
        self.row_label_w(ctx, x, y, max_w, m, t, text);
    }

    fn row_label_w(&mut self, ctx: &cairo::Context, x: i32, y: i32, max_w: f64, m: &markhor_theme::Metrics, t: &Theme, text: &str) {
        // Item M2: the label shares its row with the controls
        // (switches, segmented buttons) whose top is at y — centre
        // the label's ink in that same span so label and control
        // sit on one visual line. v0.0.215: span is the
        // settings_control_height token (24 default, grows with
        // font) instead of a literal 24. v0.0.160: ellipsised
        // into max_w (the content edge, or the control column
        // less the label_control_gap where the caller knows it).
        markhor_render::draw_text_box_vcenter(ctx, x as f64, y as f64, max_w.max(0.0), m.settings_control_height as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), text, false);
    }

    /// v0.0.161: wrapped-line count + extra height
    /// beyond one line for a full-width standalone/
    /// note line in the content column (the v0.0.160
    /// honest limit: Keyboard notes 630/648, About
    /// 591, Position 584, Markpad note 652 px at
    /// font_size 17 in the 520 column ellipsised).
    /// Painting and the neighbours below share this
    /// one computation: single-line text paints
    /// exactly as before (extra 0, default geometry
    /// unchanged); wrapped text word-wraps into cw
    /// and everything below shifts by `extra`.
    fn wrap_extra(&self, ctx: &cairo::Context, cw: i32, size: f64, m: &markhor_theme::Metrics, text: &str) -> (i32, i32) {
        let (_, lines, _) = markhor_render::wrapped_text_height(ctx, cw.max(0) as f64,
            &m.font_family, size, markhor_render::Weight::Normal, text, 0);
        let extra = (lines - 1).max(0)
            * markhor_render::line_height(m, size).ceil() as i32;
        (lines, extra)
    }

    /// Standalone full-width row label (row_label
    /// geometry when it fits one line; wrapped
    /// otherwise). Returns the extra height the
    /// rows below must shift by.
    fn standalone_row(&mut self, ctx: &cairo::Context, x: i32, y: i32, cw: i32, m: &markhor_theme::Metrics, t: &Theme, text: &str) -> i32 {
        let (lines, extra) = self.wrap_extra(ctx, cw, m.font_size, m, text);
        if lines <= 1 {
            self.row_label_w(ctx, x, y, cw.max(0) as f64, m, t, text);
        } else {
            markhor_render::draw_text_multiline(ctx, x as f64, y as f64, cw.max(0) as f64,
                &m.font_family, m.font_size, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text), text, 0, false);
        }
        self.content_bottom = self.content_bottom.max(y + m.settings_control_height + extra);
        extra
    }

    /// Full-width note line (draw_text_box geometry
    /// when it fits one line; wrapped otherwise).
    /// Returns the extra height below must shift by.
    fn note_line(&mut self, ctx: &cairo::Context, x: i32, y: f64, cw: i32, size: f64, color: Rgba, m: &markhor_theme::Metrics, text: &str) -> i32 {
        let (lines, extra) = self.wrap_extra(ctx, cw, size, m, text);
        if lines <= 1 {
            markhor_render::draw_text_box(ctx, x as f64, y, cw.max(0) as f64,
                &m.font_family, size, markhor_render::Weight::Normal, color, text, false);
        } else {
            markhor_render::draw_text_multiline(ctx, x as f64, y, cw.max(0) as f64,
                &m.font_family, size, markhor_render::Weight::Normal, color, text, 0, false);
        }
        let bottom = y.ceil() as i32
            + markhor_render::line_height(m, size).ceil() as i32 + extra;
        self.content_bottom = self.content_bottom.max(bottom);
        extra
    }

    /// v0.0.162: one segmented-button row (label +
    /// buttons) laid out by segmented_layout from
    /// measured label needs. Returns the extra
    /// height rows below must shift by when the
    /// buttons wrap (0 in the common case).
    fn segmented_row(&mut self, ctx: &cairo::Context, x: i32, y: i32, cw: i32,
                     label: &str,
                     buttons: &[(&str, bool, &str, i32)],
                     m: &markhor_theme::Metrics, t: &Theme) -> i32 {
        let meas = |text: &str| -> i32 {
            markhor_render::text_size(ctx, &m.font_family, m.font_size,
                markhor_render::Weight::Normal, text).0.ceil() as i32
        };
        let defaults: Vec<i32> = buttons.iter().map(|b| b.3).collect();
        let needs: Vec<i32> = buttons.iter()
            .map(|b| meas(b.0) + 2 * m.spacing_xs.max(0)).collect();
        let lay = segmented_layout(cw, 200, meas(label), &defaults, &needs,
                                   m.spacing_sm, m.label_control_gap);
        // Stacked rows (start_off 0) give the label
        // the whole column; side-by-side rows bound
        // it before the control column.
        let label_max = if lay.start_off == 0 { cw }
            else { (lay.start_off - m.label_control_gap).max(0) };
        self.row_label_w(ctx, x, y, label_max as f64, m, t, label);
        // Wrapped-row pitch matches the page rhythm
        // (control + spacing tokens = 44 default).
        let pitch = m.settings_control_height + m.spacing_lg + m.spacing_xs;
        for (i, (text, active, action, _)) in buttons.iter().enumerate() {
            let (off, row, w) = lay.cells[i];
            self.button(ctx, x + off, y + row * pitch, w, text, *active,
                        action, m, t);
        }
        (lay.rows - 1).max(0) * pitch
    }

    /// Measured stepper: - value + with the value box
    /// sized to its text (font20 "24..." was a fixed
    /// 60px box). Returns the end x.
    fn stepper_at(&mut self, ctx: &cairo::Context, x: i32, y: i32,
                  value: &str, minus: &str, plus: &str,
                  m: &markhor_theme::Metrics, t: &Theme) -> i32 {
        let bw = m.settings_control_height.max(30);
        self.button(ctx, x, y, bw, "\u{2212}", false, minus, m, t);
        let vw = (markhor_render::text_size(ctx, &m.font_family,
            m.font_size, markhor_render::Weight::Normal, value)
            .0.ceil() as i32 + 16)
            .max((m.font_size * 4.5) as i32).max(60);
        markhor_render::draw_text_box_vcenter(ctx,
            (x + bw + m.spacing_xs) as f64, y as f64, vw as f64,
            m.settings_control_height as f64, &m.font_family,
            m.font_size, markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text), value, true);
        let px = x + bw + m.spacing_xs + vw + m.spacing_xs;
        self.button(ctx, px, y, bw, "+", false, plus, m, t);
        px + bw
    }

    /// Measured buttons flowing left-to-right, wrapping
    /// to the next row instead of truncating/overlapping
    /// at large text. Returns y below the last row.
    fn button_flow(&mut self, ctx: &cairo::Context, x: i32, mut y: i32,
                   cw: i32, items: &[(&str, &str, bool)],
                   m: &markhor_theme::Metrics, t: &Theme) -> i32 {
        let mut bx = x;
        for (label, action, active) in items {
            let bw = (markhor_render::text_size(ctx, &m.font_family,
                m.font_size, markhor_render::Weight::Normal, label)
                .0.ceil() as i32 + 2 * m.spacing_lg).min(cw.max(40));
            if bx + bw > x + cw && bx > x {
                bx = x;
                y += m.form_row_height;
            }
            self.button(ctx, bx, y, bw, label, *active, action, m, t);
            bx += bw + m.spacing_sm;
        }
        y + m.form_row_height
    }

    fn button(&mut self, ctx: &cairo::Context, x: i32, y: i32, w: i32, label: &str, active: bool, action: &str, m: &markhor_theme::Metrics, t: &Theme) {
        // v0.0.215: token height (was literal 24; ink pad
        // ~3/3 at font17). Row pitch 44 absorbs the growth.
        // v0.0.235: never paint/hit past the content
        // right edge (card inset + grouped inset from
        // the window edge) — narrow windows ellipsise
        // the label instead of clipping the control.
        let edge = self.w - m.spacing_sm.max(0)
            - m.grouped_card_inset.max(0);
        // Font20 audit: fixed caller widths truncated
        // labels everywhere ("Check for Up..."). A
        // button is at least its measured label, capped
        // only by the content edge.
        let need = markhor_render::text_size(ctx, &m.font_family,
            m.font_size, markhor_render::Weight::Normal, label)
            .0.ceil() as i32 + 2 * m.spacing_sm.max(4);
        let w = w.max(need).min((edge - x).max(0));
        if w <= 0 { return; }
        let ch = m.settings_control_height;
        // Active = filled pair (white ink, accent minimally
        // deepened to >=4.6:1; yellow keeps black), like the
        // shared appkit button — this bespoke copy painted
        // white on the raw accent (3.65:1 dark blue).
        let (col, fg) = if active { t.colors.accent_pair() }
            else { (t.colors.c(&t.colors.background), t.colors.c(&t.colors.text)) };
        markhor_render::fill_rounded(ctx, x as f64, y as f64, w as f64, ch as f64, m.control_radius, col);
        markhor_render::stroke_rounded(ctx, x as f64, y as f64, w as f64, ch as f64, m.control_radius, t.colors.c(&t.colors.border), 1.0);
        let label_w = markhor_render::text_size(ctx, &m.font_family, m.font_size,
            markhor_render::Weight::Normal, label).0;
        let pad = markhor_appkit::button_label_pad(w, label_w, m.row_padding_x);
        markhor_render::draw_text_box_vcenter(ctx, x as f64 + pad, y as f64, (w as f64 - 2.0 * pad).max(0.0), ch as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, fg, label, true);
        self.hits.push(Hit { x, y, w, h: ch, action: action.to_string() });
    }

    // ---- v0.0.158 Theme Editor (owner: visual styling/positioning
    // without touching Rust). Every control writes the same
    // theme.toml / metrics.toml / component TOML the shell reads
    // live; there is no parallel editor store. The first editor
    // mutation snapshots both files so Revert restores the exact
    // previous bytes; Reset writes the builtin for the current
    // mode and clears metrics overrides (also revertable).

    fn te_snapshot_take(&mut self) {
        if self.te_snapshot.is_none() {
            self.te_snapshot = Some((
                std::fs::read(markhor_core::config_file("theme.toml")).ok(),
                std::fs::read(markhor_core::config_file("metrics.toml")).ok(),
            ));
        }
    }

    fn te_apply_color(&mut self, key: &str, hex: &str) {
        let Some(norm) = parse_hex_color(hex) else {
            self.status = format!("Invalid colour '{}' — use #rrggbb", hex);
            println!("SETTINGS_TE_HEX_INVALID value={}", hex);
            return;
        };
        self.te_snapshot_take();
        let mut t = Theme::load();
        if !set_theme_color(&mut t, key, &norm) {
            self.status = format!("Unknown colour token {}", key);
            return;
        }
        match t.save() {
            Ok(()) => {
                self.status = format!("{} set to {} (live)", key, norm);
                println!("SETTINGS_TE_COLOR {} {}", key, norm);
            }
            Err(e) => { let e = e.to_string(); self.status = markhor_core::names::error_friendly("Saving the theme", &e); self.status_detail = e; }
        }
    }

    fn te_set_metric(&mut self, key: &str, value: f64) {
        self.te_snapshot_take();
        let spec = TE_METRICS.iter().find(|s| s.0 == key);
        let v = match spec {
            Some((_, _, lo, hi, step, is_float)) => {
                let clamped = value.clamp(*lo, *hi);
                let snapped = (clamped / step).round() * step;
                if *is_float { (snapped * 100.0).round() / 100.0 } else { snapped.round() }
            }
            None => value,
        };
        let json = if spec.map(|s| s.5).unwrap_or(false) {
            serde_json::json!(v)
        } else {
            serde_json::json!(v as i64)
        };
        self.metrics_override_set(key, json);
        if key == "dock_icon_size" {
            // The Dock prefers dock.toml icon_size once the
            // Desktop & Dock stepper has run; keep both in
            // step so this slider is never silently dead.
            self.cfg_set("dock.toml", "icon_size",
                serde_json::json!(v as i64));
        }
        let shown_key = spec.map(|s| s.1).unwrap_or(key);
        self.status = format!("{} set to {} (live)", shown_key, fmt_metric_value(v, spec.map(|s| s.5).unwrap_or(false)));
        println!("SETTINGS_TE_METRIC {} {}", key, v);
    }

    fn te_slider_press(&mut self, x: i32, y: i32) -> bool {
        let Some(hit) = self.hits.iter()
            .find(|h| x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h)
            .cloned()
        else { return false };
        if !(hit.action.starts_with("te-slider:")
            || hit.action.starts_with("te-rgb:")
            || hit.action == "te-alpha")
        {
            return false;
        }
        self.te_drag = Some((hit.action.clone(), hit.x, hit.w));
        self.te_slider_apply(&hit.action, hit.x, hit.w, x);
        self.theme.poll();
        self.draw();
        true
    }

    fn te_slider_apply(&mut self, action: &str, track_x: i32, track_w: i32, px: i32) {
        let frac = ((px - track_x) as f64 / track_w.max(1) as f64).clamp(0.0, 1.0);
        if let Some(key) = action.strip_prefix("te-slider:") {
            if let Some((_, _, lo, hi, _, _)) = TE_METRICS.iter().find(|s| s.0 == key) {
                let v = lo + frac * (hi - lo);
                self.te_set_metric(key, v);
            }
        } else if let Some(chan) = action.strip_prefix("te-rgb:") {
            let cur = theme_color(&Theme::load(), &self.te_selected).unwrap_or("#000000".into());
            let (mut r, mut g, mut b) = hex_channels(&cur);
            let v = (frac * 255.0).round() as u8;
            match chan { "r" => r = v, "g" => g = v, _ => b = v }
            let hex = format!("#{:02x}{:02x}{:02x}", r, g, b);
            let key = self.te_selected.clone();
            self.te_apply_color(&key, &hex);
            self.te_hex = hex;
            self.te_hex_c = self.te_hex.len();
        } else if action == "te-alpha" {
            self.te_snapshot_take();
            let mut t = Theme::load();
            t.colors.surface_alpha = ((0.3 + frac * 0.7) * 100.0).round() / 100.0;
            let a = t.colors.surface_alpha;
            match t.save() {
                Ok(()) => {
                    self.status = format!("Surface opacity {:.0}% (live)", a * 100.0);
                    println!("SETTINGS_TE_ALPHA {}", a);
                }
                Err(e) => { let e = e.to_string(); self.status = markhor_core::names::error_friendly("Saving the theme", &e); self.status_detail = e; }
            }
        }
    }

    fn te_dispatch(&mut self, action: &str) {
        if let Some(key) = action.strip_prefix("te-select:") {
            self.te_selected = key.to_string();
            self.te_hex = theme_color(&Theme::load(), key).unwrap_or_default();
            self.te_hex_c = self.te_hex.len();
            self.status = format!("Editing colour {}", key);
            println!("SETTINGS_TE_SELECT {}", key);
        } else if let Some(hex) = action.strip_prefix("te-swatch:") {
            let key = self.te_selected.clone();
            self.te_apply_color(&key, hex);
            self.te_hex = hex.to_string();
            self.te_hex_c = self.te_hex.len();
        } else if let Some(field) = action.strip_prefix("te-field:") {
            self.te_focus = Some(match field {
                "name" => "name",
                _ => "hex",
            });
            self.focus_search = false;
        } else if action == "te-hex-apply" {
            let key = self.te_selected.clone();
            let hex = self.te_hex.clone();
            self.te_apply_color(&key, &hex);
        } else if action == "te-revert" {
            match self.te_snapshot.take() {
                Some((theme_bytes, metrics_bytes)) => {
                    let restore = |name: &str, bytes: Option<Vec<u8>>| {
                        let path = markhor_core::config_file(name);
                        match bytes {
                            Some(b) => { let _ = std::fs::write(&path, b); }
                            None => { let _ = std::fs::remove_file(&path); }
                        }
                    };
                    restore("theme.toml", theme_bytes);
                    restore("metrics.toml", metrics_bytes);
                    self.status = "Reverted to the theme before editing".into();
                    println!("SETTINGS_TE_REVERT");
                }
                None => self.status = "Nothing to revert yet".into(),
            }
        } else if action == "te-reset" {
            self.te_snapshot_take();
            let mode = Theme::load().mode.clone();
            let b = Theme::builtin(&mode);
            match b.save() {
                Ok(()) => {
                    let _ = std::fs::remove_file(markhor_core::config_file("metrics.toml"));
                    self.status = format!("Reset to Markhor {} defaults (Revert undoes this)", mode);
                    println!("SETTINGS_TE_RESET {}", mode);
                }
                Err(e) => self.status = format!("Reset failed: {}", e),
            }
        } else if let Some(path) = action.strip_prefix("te-preset:") {
            match std::fs::read_to_string(path) {
                Ok(text) => {
                    self.te_snapshot_take();
                    match apply_preset_text(&text) {
                        Ok(name) => {
                            self.status = format!("Preset {} applied (Revert undoes this)", name);
                            println!("SETTINGS_TE_PRESET {}", name);
                        }
                        Err(e) => {
                            self.status = format!("Preset not applied: {}", e);
                            println!("SETTINGS_TE_PRESET_FAIL {}", e);
                        }
                    }
                }
                Err(e) => self.status = format!("Preset unreadable: {}", e),
            }
        } else if action == "te-save-preset" {
            let name = self.te_name.trim().to_string();
            if name.is_empty() {
                self.status = "Type a preset name first".into();
            } else {
                let dir = markhor_core::config_dir().join("themes");
                let _ = std::fs::create_dir_all(&dir);
                let path = dir.join(format!("{}.toml", preset_slug(&name)));
                match std::fs::write(&path, export_preset_text(&name)) {
                    Ok(()) => {
                        self.status = format!("Preset saved to {}", path.display());
                        println!("SETTINGS_TE_SAVE {}", path.display());
                    }
                    Err(e) => self.status = format!("Preset save failed: {}", e),
                }
            }
        } else if action == "te-export" {
            // v0.0.229: save panel, not a typed path.
            // Cancel writes no export file.
            self.open_theme_panel(true);
        } else if action == "te-import" {
            self.open_theme_panel(false);
        } else if let Some(kind) = action.strip_prefix("te-widget:") {
            // Widget choices (widgets.toml, watched live by
            // markhor-widgets) through the shared model the
            // Desktop & Dock switches use: a missing file is
            // Clock + Calendar (these chips used to claim all
            // five), an empty set stays empty, and the master
            // switch in the same file is preserved.
            if let Some(cfg) = self.widgets_toggle_kind(kind) {
                println!("SETTINGS_TE_WIDGET {} {}", kind, cfg.selected.join(","));
            }
        } else if let Some(page) = action.strip_prefix("te-goto:") {
            self.page = page.to_string();
            self.content_scroll = 0;
            println!("SETTINGS_PAGE {}", page);
        }
    }

    fn te_field(&mut self, ctx: &cairo::Context, x: i32, y: i32, w: i32, text: &str, cursor: usize, field: &'static str, placeholder: &str, m: &markhor_theme::Metrics, t: &Theme) {
        let focused = self.te_focus == Some(field);
        let ch = m.settings_control_height;
        markhor_render::fill_rounded(ctx, x as f64, y as f64, w as f64, ch as f64, m.control_radius, t.colors.c(&t.colors.background));
        let stroke = if focused { t.colors.c(&t.colors.accent) } else { t.colors.c(&t.colors.border) };
        markhor_render::stroke_rounded(ctx, x as f64, y as f64, w as f64, ch as f64, m.control_radius, stroke, if focused { 2.0 } else { 1.0 });
        let shown = if text.is_empty() { placeholder } else { text };
        let col = if text.is_empty() { t.colors.c(&t.colors.text_secondary) } else { t.colors.c(&t.colors.text) };
        markhor_render::draw_text_box_vcenter(ctx, (x + 8) as f64, y as f64, (w - 16) as f64, ch as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, col, shown, false);
        if focused {
            let (tw, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, &text[..cursor.min(text.len())]);
            markhor_render::set(ctx, t.colors.c(&t.colors.accent));
            ctx.rectangle(x as f64 + 8.0 + tw, y as f64 + (ch as f64 - 16.0) / 2.0, 1.5, 16.0);
            let _ = ctx.fill();
        }
        self.hits.push(Hit { x, y, w, h: ch, action: format!("te-field:{}", field) });
    }

    fn te_slider(&mut self, ctx: &cairo::Context, x: i32, y: i32, cw: i32, label: &str, value: f64, lo: f64, hi: f64, readout: &str, action: &str, m: &markhor_theme::Metrics, t: &Theme) {
        // v0.0.160: the track shifts right for the
        // measured canonical label (uniform column,
        // label bounded before it) instead of the
        // label painting under the track at larger
        // text sizes; +180 at the default size.
        let lines = self.lines_geometry(ctx, m);
        self.row_label_w(ctx, x, y, lines.slider_label_max, m, t, label);
        let tx = x + lines.slider_track_off;
        let readout_w = (markhor_render::text_size(ctx, &m.font_family,
            m.font_size, markhor_render::Weight::Normal, readout)
            .0.ceil() as i32 + 12).max(70);
        let tw = (cw - lines.slider_track_off - readout_w).max(40);
        let frac = ((value - lo) / (hi - lo).max(f64::EPSILON)).clamp(0.0, 1.0);
        let ch = m.settings_control_height;
        let cy = y + ch / 2;
        markhor_render::fill_rounded(ctx, tx as f64, (cy - 3) as f64, tw as f64, 6.0, 3.0, t.colors.c(&t.colors.border));
        markhor_render::fill_rounded(ctx, tx as f64, (cy - 3) as f64, (tw as f64 * frac).max(6.0), 6.0, 3.0, t.colors.c(&t.colors.accent));
        let kx = tx as f64 + tw as f64 * frac;
        ctx.arc(kx, cy as f64, 9.0, 0.0, std::f64::consts::TAU);
        markhor_render::set(ctx, Rgba(1.0, 1.0, 1.0, 1.0));
        let _ = ctx.fill();
        markhor_render::stroke_rounded(ctx, kx - 9.0, cy as f64 - 9.0, 18.0, 18.0, 9.0, t.colors.c(&t.colors.border), 1.0);
        markhor_render::draw_text_box_vcenter(ctx, (tx + tw + 10) as f64, y as f64, (readout_w - 10).max(30) as f64, ch as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), readout, false);
        self.hits.push(Hit { x: tx, y, w: tw, h: ch, action: action.to_string() });
    }

    fn page_theme_editor(&mut self, ctx: &cairo::Context, x: i32, cw: i32, m: &markhor_theme::Metrics, t: &Theme) {
        self.heading(ctx, x, heading_y(m), m, t, "Theme Editor");
        let mut y = page_top(m);
        let note_extra = self.note_line(ctx, x, y as f64, cw, m.small_font_size,
            t.colors.c(&t.colors.text_secondary), m,
            "Every change applies live. Revert undoes this session\u{2019}s edits.");
        y += m.list_row_height + note_extra;
        // Presets (shipped + user-saved).
        self.row_label(ctx, x, y, m, t, "Presets");
        y += m.sidebar_row_height;
        let presets = list_presets();
let mut bx = x;
        let mut by = y;
        for (name, path) in &presets {
            let (tw, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, name);
            let bw = (tw as i32 + 28).max(90);
            if bx + bw > x + cw && bx > x {
                bx = x;
                by += m.comfortable_row_height;
            }
            self.button(ctx, bx, by, bw, name, t.name == *name, &format!("te-preset:{}", path.display()), m, t);
            bx += bw + m.spacing_md;
        }
        y = by + m.settings_control_height + m.section_gap;
        y = self.button_flow(ctx, x, y, cw, &[
            ("Revert", "te-revert", false),
            ("Reset to defaults", "te-reset", false)], m, t);
        let teoff = control_col_off(ctx,
            &["Save preset", "Export / Import", "Editing: Secondary text"],
            180, m).min((cw - 260).max(140));
        // Save / export / import (file-path based, honest UI).
        self.row_label(ctx, x, y, m, t, "Save preset");
        let name = self.te_name.clone();
        self.te_field(ctx, x + teoff, y, 190, &name, self.te_name_c, "name", "Preset name", m, t);
        self.button(ctx, x + teoff + 202, y, 90, "Save", false, "te-save-preset", m, t);
        y += m.comfortable_row_height;
        self.row_label(ctx, x, y, m, t, "Export / Import");
        // v0.0.229: open/save panel instead of a raw
        // path field.
        self.button_flow(ctx, x + teoff, y, (cw - teoff).max(80), &[
            ("Export…", "te-export", false),
            ("Import…", "te-import", false)], m, t);
        {
            let shift = content_viewport(self.w, self.h, self.eff_sidebar_w(m), m).offset
                - self.content_scroll;
            let line = format!(
                "SETTINGS_TE_GEOM export_xy={},{} import_xy={},{}",
                x + teoff + 55,
                y + m.settings_control_height / 2 + shift,
                x + teoff + 177,
                y + m.settings_control_height / 2 + shift
            );
            if !self.lines_log.contains(&line) {
                self.lines_log.push(line.clone());
                println!("{}", line);
            }
        }
        y += m.form_row_height;
        // Colours: two-column swatch list.
        self.row_label(ctx, x, y, m, t, "Colours (click to edit)");
        y += m.sidebar_row_height;
        let hex_w = markhor_render::text_size(ctx, &m.font_family,
            m.small_font_size, markhor_render::Weight::Normal, "#ffffff")
            .0.ceil() as i32 + m.spacing_sm;
        let label_need = TE_COLORS.iter().map(|(_, l)|
            markhor_render::text_size(ctx, &m.font_family, m.font_size,
                markhor_render::Weight::Normal, l).0.ceil() as i32)
            .max().unwrap_or(0);
        let cols = if cw / 2 >= 40 + label_need + hex_w { 2 } else { 1 };
        let col_w = cw / cols;
        for (i, (key, label)) in TE_COLORS.iter().enumerate() {
            let cxp = x + (i as i32 % cols) * col_w;
            let ryp = y + (i as i32 / cols) * m.comfortable_row_height;
            let hex = theme_color(t, key).unwrap_or_default();
            markhor_render::fill_rounded(ctx, cxp as f64, ryp as f64, 24.0, 24.0, m.radius_sm, Rgba::rgb(&hex));
            markhor_render::stroke_rounded(ctx, cxp as f64, ryp as f64, 24.0, 24.0, m.radius_sm,
                if self.te_selected == *key { t.colors.c(&t.colors.accent) } else { t.colors.c(&t.colors.border) },
                if self.te_selected == *key { 2.0 } else { 1.0 });
            markhor_render::draw_text_box_vcenter(ctx, (cxp + 32) as f64, ryp as f64, (col_w - 40 - hex_w).max(0) as f64, m.settings_control_height as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), label, false);
            markhor_render::draw_text_box_vcenter(ctx, (cxp + col_w - hex_w) as f64, ryp as f64, hex_w as f64, m.settings_control_height as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &hex, false);
            self.hits.push(Hit { x: cxp, y: ryp, w: col_w - 8, h: 28, action: format!("te-select:{}", key) });
        }
        y += ((TE_COLORS.len() as i32 + cols - 1) / cols) * m.comfortable_row_height + m.spacing_sm;
        // Selected colour editor: hex field, palette, RGB sliders.
        let sel_label = TE_COLORS.iter().find(|(k, _)| *k == self.te_selected).map(|(_, l)| *l).unwrap_or("Accent");
        self.row_label(ctx, x, y, m, t, &format!("Editing: {}", sel_label));
        let hex = self.te_hex.clone();
        self.te_field(ctx, x + teoff, y, 140, &hex, self.te_hex_c, "hex", "#rrggbb", m, t);
        self.button(ctx, x + teoff + 152, y, 90, "Apply hex", false, "te-hex-apply", m, t);
        y += m.comfortable_row_height;
        let mut sx = x + teoff;
        let mut sy = y;
        for sw in TE_SWATCHES {
            if sx + 24 > x + cw {
                sx = x + teoff;
                sy += m.sidebar_row_height;
            }
            markhor_render::fill_rounded(ctx, sx as f64, sy as f64, 24.0, 24.0, m.radius_sm, Rgba::rgb(sw));
            markhor_render::stroke_rounded(ctx, sx as f64, sy as f64, 24.0, 24.0, m.radius_sm, t.colors.c(&t.colors.border), 1.0);
            self.hits.push(Hit { x: sx, y: sy, w: 24, h: 24, action: format!("te-swatch:{}", sw) });
            sx += 30;
        }
        y = sy + m.settings_control_height + m.card_padding;
        let cur = theme_color(t, &self.te_selected).unwrap_or("#000000".into());
        let (r, g, b) = hex_channels(&cur);
        self.te_slider(ctx, x, y, cw, "Red", r as f64, 0.0, 255.0, &r.to_string(), "te-rgb:r", m, t);
        y += m.comfortable_row_height;
        self.te_slider(ctx, x, y, cw, "Green", g as f64, 0.0, 255.0, &g.to_string(), "te-rgb:g", m, t);
        y += m.comfortable_row_height;
        self.te_slider(ctx, x, y, cw, "Blue", b as f64, 0.0, 255.0, &b.to_string(), "te-rgb:b", m, t);
        y += m.comfortable_row_height;
        self.te_slider(ctx, x, y, cw, "Surface opacity", t.colors.surface_alpha, 0.3, 1.0,
            &format!("{:.0}%", t.colors.surface_alpha * 100.0), "te-alpha", m, t);
        y += m.form_row_height;
        // Geometry metric sliders, grouped.
        self.row_label(ctx, x, y, m, t, "Geometry & spacing");
        y += m.sidebar_row_height;
        // v0.0.180: values from THIS frame's metrics
        // snapshot. Re-reading metrics.toml per band
        // meant bands painted either side of a slider
        // write laid out with different spacing —
        // duplicated/overlapping rows mid-scroll.
        let eff_map = serde_json::to_value(m).unwrap_or_default();
        let mut group = "";
        for (key, label, lo, hi, _step, is_float) in TE_METRICS {
            let gname = metric_group(key);
            if gname != group {
                group = gname;
                markhor_render::draw_text_box(ctx, x as f64, (y + m.spacing_md) as f64, cw as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), group, false);
                y += m.comfortable_row_height;
            }
            let v = eff_map.get(key).and_then(|v| v.as_f64()).unwrap_or(*lo);
            self.te_slider(ctx, x, y, cw, label, v, *lo, *hi, &fmt_metric_value(v, *is_float),
                &format!("te-slider:{}", key), m, t);
            y += m.comfortable_row_height;
        }
        y += m.section_gap;
        // Positioning mirrors (single source: same files the
        // Desktop & Dock / Menu Bar / Control Hub pages write).
        self.row_label(ctx, x, y, m, t, "Positioning");
        y += m.sidebar_row_height;
        let dv = markhor_core::read_toml_json(&markhor_core::config_file("dock.toml"));
        let magn = dv.get("magnification").and_then(|v| v.as_bool()).unwrap_or(false);
        let hide = dv.get("autohide").and_then(|v| v.as_bool()).unwrap_or(false);
        let size = dv.get("icon_size").and_then(|v| v.as_i64()).unwrap_or(m.dock_icon_size as i64);
        self.row_label(ctx, x, y, m, t, "Dock position: Bottom");
        self.button(ctx, x + 300, y, 30, "-", false, "dock-size:-", m, t);
        markhor_render::draw_text_box_vcenter(ctx, (x + 338) as f64, y as f64, 60.0, m.settings_control_height as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &format!("{} px", size), true);
        self.button(ctx, x + 406, y, 30, "+", false, "dock-size:+", m, t);
        y += m.form_row_height;
        y += m.form_row_height + self.switch_row(ctx, x, y, "Dock magnification", magn, "dock:magnification", m, t);
        y += m.form_row_height + self.switch_row(ctx, x, y, "Dock automatically hide", hide, "dock:autohide", m, t);
        // v0.0.246: same dock.toml key as Desktop & Dock.
        let reserve = dv.get("reserve_space").and_then(|v| v.as_bool()).unwrap_or(false);
        y += m.form_row_height + self.switch_row(ctx, x, y, "Reserve space for Dock", reserve, "dock:reserve_space", m, t);
        self.row_label(ctx, x, y, m, t, "Desktop widget choices");
        y += m.sidebar_row_height;
        // Shared model: same defaults/selection as the
        // Desktop & Dock switches and markhor-widgets.
        let kinds = markhor_core::widgets::WidgetsConfig::load().selected;
        let mut wx = x;
        for (kind, label) in markhor_core::widgets::KINDS {
            let (tw, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, label);
            let bw = (tw as i32 + 28).max(76);
            if wx + bw > x + cw && wx > x {
                wx = x;
                y += m.comfortable_row_height;
            }
            self.button(ctx, wx, y, bw, label, kinds.iter().any(|k| k == kind), &format!("te-widget:{}", kind), m, t);
            wx += bw + m.spacing_md;
        }
        y += m.form_row_height;
        self.row_label(ctx, x, y, m, t, "Hot Edges");
        y += m.sidebar_row_height;
        let cv = markhor_core::read_toml_json(&markhor_core::config_file("corners.toml"));
        let corner_label = |k: &str| -> String {
            match cv.get(k).and_then(|v| v.as_str()).unwrap_or("none") {
                "mission-control" => "Mission Deck".into(),
                "launchpad" => "Markpad".into(),
                "notification-center" => "Notice Center".into(),
                "lock-screen" => "Lock Screen".into(),
                "show-desktop" => "Show Desktop".into(),
                _ => "Off".into(),
            }
        };
        self.button(ctx, x, y, 200, &format!("Top-left: {}", corner_label("top_left")), false, "modal:corner:tl", m, t);
        self.button(ctx, x + 212, y, 200, &format!("Top-right: {}", corner_label("top_right")), false, "modal:corner:tr", m, t);
        y += m.comfortable_row_height;
        self.button(ctx, x, y, 200, &format!("Bottom-left: {}", corner_label("bottom_left")), false, "modal:corner:bl", m, t);
        self.button(ctx, x + 212, y, 200, &format!("Bottom-right: {}", corner_label("bottom_right")), false, "modal:corner:br", m, t);
        y += m.form_row_height;
        self.button(ctx, x, y, 190, "Menu Bar items…", false, "te-goto:panel-items", m, t);
        self.button(ctx, x + 202, y, 220, "Control Hub modules…", false, "te-goto:control-center", m, t);
        y += m.form_row_height;
        self.note_line(ctx, x, y as f64, cw, m.small_font_size,
            t.colors.c(&t.colors.text_secondary), m,
            "Positioning is token-level (Dock, panel, widgets, sidebars) — see docs/CUSTOMISATION.md for every token.");
    }

    fn page_appearance(&mut self, ctx: &cairo::Context, x: i32, cw: i32, m: &markhor_theme::Metrics, t: &Theme) {
        // Item P4 (v0.0.14): the page is laid out with a y cursor
        // because the icon-theme chip list wraps — every
        // installed theme gets a chip, however many there are.
        self.heading(ctx, x, heading_y(m), m, t, "Appearance");
        // v0.0.236: label column shifts right for the
        // measured widest label + label_control_gap
        // (fixed 130 overlapped "Compositing" at
        // font_size 17); 130 at the default text size.
        let loff = control_col_off(ctx, &["Mode", "Accent",
            "Text size", "Font", "Text smoothing", "Hinting",
            "Subpixel order", "Wallpaper", "Icon theme",
            "Terminal", "Compositing"], 130, m);
        let label_need = ["Mode", "Accent", "Text size",
            "Font", "Text smoothing", "Hinting",
            "Subpixel order", "Wallpaper", "Icon theme",
            "Terminal", "Compositing"].iter().map(|l| markhor_render::text_size(
            ctx, &m.font_family, m.font_size,
            markhor_render::Weight::Normal, l).0.ceil() as i32)
            .max().unwrap_or(0);
        let mut y = page_top(m);
        // v0.0.212: selection modal with a mini-window
        // preview per mode (was three blind buttons).
        let mode_label = match t.mode.as_str() {
            "dark" => "Dark — change",
            "high-contrast" => "High Contrast — change",
            _ => "Light — change",
        };
        y += self.appearance_change_row(ctx, x, y, cw, loff,
            "mode", "Mode", mode_label, "modal:mode", m, t);
        self.row_label(ctx, x, y, m, t, "Accent");
        let accents = ["#0071e3", "#bf5af2", "#ff375f", "#ff9500", "#30d158", "#64d2ff"];
        // v0.0.235: dot pitch shrinks so the last dot
        // stays inside the card at rail widths.
        let dot_pitch = 32.min(((cw - 130 - 22) / 5).max(22));
        let mut ax = x + loff;
        for a in accents {
            let c = Rgba::rgb(a);
            ctx.arc(ax as f64 + 11.0, y as f64 + 11.0, 11.0, 0.0, std::f64::consts::TAU);
            markhor_render::set(ctx, c);
            let _ = ctx.fill();
            if t.colors.accent.eq_ignore_ascii_case(a) {
                markhor_render::stroke_rounded(ctx, ax as f64, y as f64, 22.0, 22.0, 11.0, t.colors.c(&t.colors.text), 2.0);
            }
            self.hits.push(Hit { x: ax, y, w: 22, h: 22, action: format!("accent:{}", a) });
            ax += dot_pitch;
        }
        // v0.0.233: shared markhor-appkit colour panel
        // (hosted by markhor-portal) for a custom accent —
        // replaces any GtkColorChooser hand-off.
        // v0.0.235: Custom wraps under the dots when
        // the row cannot fit the content column
        // (was clipped off-card below ~700 px).
        let custom_w = 92.max(markhor_appkit::button_width(ctx, "Custom…", m));
        if ax + m.spacing_xs + custom_w <= x + cw {
            self.button(ctx, ax + m.spacing_xs, y - 2, custom_w, "Custom…",
                false, "accent-custom", m, t);
            y += m.form_row_height;
        } else {
            self.button(ctx, x + loff, y + m.form_row_height - 2, custom_w,
                "Custom…", false, "accent-custom", m, t);
            y += 2 * m.form_row_height;
        }
        self.row_label(ctx, x, y, m, t, "Text size");
        self.stepper_at(ctx, x + loff, y,
            &format!("{} pt", m.font_size as i32),
            "font:-", "font:+", m, t);
        y += m.form_row_height;
        // Item P4: UI font family — the pick is the
        // metrics font_family token, republished
        // session-wide by the theme daemon
        // (Gtk/FontName) and read live by every Markhor
        // component. v0.0.212: selection modal with
        // a specimen preview (was click-to-cycle).
        let fam_label = format!("{} — change", m.font_family);
        y += self.appearance_change_row(ctx, x, y, cw, loff,
            "font", "Font", &fam_label, "modal:font", m, t);
        // Typography smoothing (batch 8): real Cairo/Pango
        // font options applied by markhor-render to Markhor
        // text. System preserves fontconfig defaults.
        y += m.form_row_height + self.segmented_row(ctx, x, y, cw,
            "Text smoothing", &[
                ("System", m.text_antialias == "system", "textaa:system", 76),
                ("Gray", m.text_antialias == "gray", "textaa:gray", 64),
                ("Subpixel", m.text_antialias == "subpixel", "textaa:subpixel", 92),
                ("None", m.text_antialias == "none", "textaa:none", 64),
            ], m, t);
        y += m.form_row_height + self.segmented_row(ctx, x, y, cw,
            "Hinting", &[
                ("System", m.text_hinting == "system", "texthint:system", 76),
                ("None", m.text_hinting == "none", "texthint:none", 64),
                ("Slight", m.text_hinting == "slight", "texthint:slight", 76),
                ("Medium", m.text_hinting == "medium", "texthint:medium", 84),
                ("Full", m.text_hinting == "full", "texthint:full", 64),
            ], m, t);
        if m.text_antialias == "subpixel" {
            y += m.form_row_height + self.segmented_row(ctx, x, y, cw,
                "Subpixel order", &[
                    ("RGB", m.text_subpixel_order == "rgb", "textsub:rgb", 64),
                    ("BGR", m.text_subpixel_order == "bgr", "textsub:bgr", 64),
                    ("VRGB", m.text_subpixel_order == "vrgb", "textsub:vrgb", 72),
                    ("VBGR", m.text_subpixel_order == "vbgr", "textsub:vbgr", 72),
                ], m, t);
        }
        let extra = self.note_line(ctx, x, y as f64, cw, m.small_font_size,
            t.colors.c(&t.colors.text_secondary), m,
            "Smoothing applies to Markhor text; other apps keep their own font settings.");
        y += m.sidebar_row_height + extra;
        self.row_label(ctx, x, y, m, t, "Wallpaper");
        // v0.0.229: mini desktop preview + effective
        // name/mode; click opens the Wallpaper page
        // (was a modal over theme.wallpaper, invisible
        // on Places with an override).
        let wp_spec = markhor_theme::wallpaper::Store::load().effective_default(t);
        if let Some(surf) = self.wp_surface(&wp_spec, 64, 36, t) {
            let _ = ctx.save();
            markhor_render::rounded_rect(ctx, (x + loff) as f64, (y - 6) as f64, 64.0, 36.0, m.radius_sm);
            ctx.clip();
            let _ = ctx.set_source_surface(&surf, (x + loff) as f64, (y - 6) as f64);
            let _ = ctx.paint();
            let _ = ctx.restore();
            markhor_render::stroke_rounded(ctx, (x + loff) as f64, (y - 6) as f64, 64.0, 36.0,
                m.radius_sm, t.colors.c(&t.colors.border), 1.0);
        }
        let wp_label = format!("{} · {} — change", wp_spec.label(), wp_spec.mode.short_label());
        let (wp_tw, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, &wp_label);
        // v0.0.234 sweep: min must never exceed max —
        // clamp(190, max(140)) panicked Settings at
        // narrow widths (cw < 392) on Appearance.
        let wp_max = (cw - loff - 72).max(60);
        let wp_need = wp_tw.ceil() as i32 + 2 * m.spacing_xs;
        // v0.0.236: label cannot fit beside the preview
        // (font17 narrow: "Aurora Light ·…" ellipsised) —
        // stack the button full-width under the preview
        // row instead of truncating it.
        let (wp_w, wp_stacked) = if wp_need + 28 - 2 * m.spacing_xs <= wp_max {
            let w = ((wp_tw as i32) + 28).clamp(60.min(wp_max), wp_max);
            self.button(ctx, x + loff + 72, y, w, &wp_label, false, "page:wallpaper", m, t);
            (w, 0)
        } else {
            let w = (wp_need + 2 * m.spacing_sm).min(cw.max(0));
            self.button(ctx, x, y + m.form_row_height, w, &wp_label, false, "page:wallpaper", m, t);
            y += m.form_row_height;
            (w, 1)
        };
        y += m.form_row_height;
        // Item P4: icon theme — ALL installed themes
        // (system + user + vendored), live-applied
        // via theme.toml. v0.0.212: selection modal
        // with sample-icon preview (was blind chips).
        let icon_label = format!("{} — change", markhor_core::names::theme_friendly(&t.icon_theme));
        y += self.appearance_change_row(ctx, x, y, cw, loff,
            "icon-theme", "Icon theme", &icon_label,
            "modal:icon-theme", m, t);
        // Item P6: mac-style icon remapping preference.
        y += m.form_row_height + self.switch_row(ctx, x, y, "Mac-style icons for Linux apps", m.mac_style_icons, "macicons", m, t);
        // v0.0.233 (audit E2.3): GTK apps follow the
        // token-generated Markhor GTK theme; off is the
        // Adwaita escape hatch. Real token, republished
        // live by markhor-theme (Gtk/ThemeName + regenerated
        // CSS + libadwaita marked block).
        y += m.form_row_height + self.switch_row(ctx, x, y, "GTK apps follow Markhor theme", m.gtk_follow_theme, "gtkfollow", m, t);
        // Terminal profile (v0.0.10, H2).
        self.row_label(ctx, x, y, m, t, "Terminal");
        let tprof = markhor_core::read_toml_json(&markhor_core::config_file("terminal.toml"))
            .get("profile")
            .and_then(|v| v.as_str())
            .unwrap_or("pro")
            .to_string();
        // v0.0.235: segmented widths shrink to fit cw.
        let tbw = 70.min(((cw - loff - m.spacing_sm) / 2).max(0));
        self.button(ctx, x + loff, y, tbw, "Pro", tprof == "pro", "termprof:pro", m, t);
        self.button(ctx, x + loff + tbw + m.spacing_sm, y, tbw, "Basic", tprof == "basic", "termprof:basic", m, t);
        y += m.form_row_height;
        // Terminal menu bar (v0.0.54): macOS Terminal has none;
        // terminal.toml show_menubar, default off.
        let show_menubar = markhor_core::read_toml_json(&markhor_core::config_file("terminal.toml"))
            .get("show_menubar")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        y += m.form_row_height + self.switch_row(ctx, x, y, "Show Terminal menu bar", show_menubar, "termmenu", m, t);
        {
            let tv = markhor_core::read_toml_json(
                &markhor_core::config_file("terminal.toml"));
            let blink = tv.get("cursor_blink")
                .and_then(|v| v.as_bool()).unwrap_or(true);
            y += m.form_row_height + self.switch_row(ctx, x, y,
                "Terminal cursor blink", blink, "termblink", m, t);
            let pad = tv.get("padding_px")
                .and_then(|v| v.as_i64()).unwrap_or(10);
            self.row_label_w(ctx, x, y,
                (loff - m.label_control_gap).max(0) as f64, m, t,
                "Terminal padding");
            self.stepper_at(ctx, x + loff, y, &format!("{} px", pad),
                "termpad:-", "termpad:+", m, t);
            y += m.form_row_height;
        }
        // Compositing (item I5). v0.0.243: the segmented
        // buttons shrank below the measured label need
        // ("Au...") at 640/font20. Inline layout is
        // unchanged when three measured segments fit
        // beside the label (70 floor kept); otherwise
        // the segmented row stacks under the label at
        // full content width (v0.0.242 pattern).
        self.row_label(ctx, x, y, m, t, "Compositing");
        let comp_mode = markhor_core::read_toml_json(&markhor_core::config_file("wm.toml"))
            .get("comp_mode")
            .and_then(|v| v.as_str())
            .unwrap_or("auto")
            .to_string();
        let seg_need = ["Auto", "On", "Off"].iter().map(|l|
            markhor_render::text_size(ctx, &m.font_family,
                m.font_size, markhor_render::Weight::Normal, l).0 as i32
                + 28).max().unwrap_or(0);
        let avail = (cw - loff).max(0);
        let orig_need = 3 * seg_need + 2 * m.spacing_sm;
        let (cbw, stacked, bx, by) = if orig_need <= avail {
            (seg_need.max(70).min((avail - 2 * m.spacing_sm) / 3),
             0, x + loff, y)
        } else {
            (((cw - 2 * m.spacing_sm) / 3).max(0), 1, x,
             y + m.sidebar_row_height)
        };
        let log = format!(
            "SETTINGS_SEGMENT_ROW row=compositing w={} cw={} avail={} orig_need={} need={} seg_w={} stacked={}",
            self.w, cw, avail, orig_need, seg_need, cbw, stacked);
        if !self.lines_log.contains(&log) {
            println!("{}", log);
            self.lines_log.push(log);
        }
        self.button(ctx, bx, by, cbw, "Auto", comp_mode == "auto", "compmode:auto", m, t);
        self.button(ctx, bx + cbw + m.spacing_sm, by, cbw, "On", comp_mode == "on", "compmode:on", m, t);
        self.button(ctx, bx + 2 * (cbw + m.spacing_sm), by, cbw, "Off", comp_mode == "off", "compmode:off", m, t);
        y += if stacked == 1 {
            m.sidebar_row_height + m.large_row_height
        } else {
            m.large_row_height
        };
        // Theme gallery: one-click presets (mode + accent + wallpaper).
        self.row_label(ctx, x, y, m, t, "Themes");
        let presets = [
            ("Aurora Light", "#0071e3"),
            ("Aurora Dark", "#0a84ff"),
            ("Graphite", "#8e8e93"),
            ("Rose", "#ff375f"),
            ("Forest", "#30d158"),
            ("Midnight", "#bf5af2"),
        ];
        // v0.0.227 Themes grid on tokens (was label->card
        // 34, card 48, row advance 60, dot centre +20,
        // text +40 — matching nothing else): label row
        // advances sidebar_row_height (32, -2), card
        // height is the form pitch (48 exact), row
        // advance card + spacing_md (60 exact), dot
        // inset spacing_sm, text after dot + spacing_sm
        // (40 exact).
        let card_gap = m.spacing_md;
        // v0.0.236: columns by measured preset need
        // (font17: "Aurora Light" ellipsised at 3 cols
        // even at 800 wide, and at 2 cols narrow);
        // v0.0.235 128 floor kept as the card minimum.
        let text_off = m.spacing_sm + 24 + m.spacing_sm;
        let themes_need = presets.iter().map(|(n, _)| {
            markhor_render::text_size(ctx, &m.font_family,
                m.small_font_size, markhor_render::Weight::Semibold,
                n).0.ceil() as i32 }).max().unwrap_or(0);
        let cols = [3, 2, 1].into_iter().find(|c| {
            let w = (cw - (c - 1) * card_gap) / c;
            w >= 128 && w - text_off - m.selection_padding_x
                >= themes_need
        }).unwrap_or(1);
        let card_w = ((cw - (cols - 1) * card_gap) / cols).max(0);
        let card_h = m.form_row_height;
        let mut gx = x;
        let mut gy = y + m.sidebar_row_height;
        for (i, (name, accent)) in presets.iter().enumerate() {
            if i > 0 && i as i32 % cols == 0 {
                gx = x;
                gy += card_h + card_gap;
            }
            markhor_render::fill_rounded(ctx, gx as f64, gy as f64, card_w as f64, card_h as f64, m.radius_lg, t.colors.c(&t.colors.background));
            markhor_render::stroke_rounded(ctx, gx as f64, gy as f64, card_w as f64, card_h as f64, m.radius_lg, t.colors.c(&t.colors.border).with_alpha(m.grouped_separator_alpha), 1.0);
            ctx.arc(gx as f64 + (m.spacing_sm + 12) as f64, gy as f64 + (card_h / 2) as f64, 12.0, 0.0, std::f64::consts::TAU);
            markhor_render::set(ctx, Rgba::rgb(accent));
            let _ = ctx.fill();
            markhor_render::draw_text_box_vcenter(ctx, (gx + text_off) as f64, gy as f64, (card_w - text_off - m.selection_padding_x) as f64, card_h as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), name, false);
            self.hits.push(Hit { x: gx, y: gy, w: card_w, h: card_h, action: format!("preset:{}", name) });
            gx += card_w + card_gap;
        }
        // v0.0.236 proof log: measured label need vs
        // painted avail per Appearance row family.
        let lines = self.lines_geometry(ctx, m);
        let switch_need = ["Mac-style icons for Linux apps",
            "GTK apps follow Markhor theme"].iter().map(|l| {
            markhor_render::text_size(ctx, &m.font_family,
                m.font_size, markhor_render::Weight::Normal, l)
                .0.ceil() as i32 }).max().unwrap_or(0);
        let switch_lines = ["Mac-style icons for Linux apps",
            "GTK apps follow Markhor theme"].iter().map(|l| {
            markhor_render::wrapped_text_height(
                ctx, lines.switch_label_max, &m.font_family,
                m.font_size, markhor_render::Weight::Normal, l, 0).1
            }).max().unwrap_or(1);
        // v0.0.239: wrapped switch row geometry — the
        // pitch rows below actually advance by, and
        // the layout gap from the wrapped block's
        // bottom to the next row's first line.
        let switch_lh = markhor_render::line_height(m, m.font_size).ceil() as i32;
        let (_, switch_block, switch_extra) = switch_wrap_layout(
            switch_lines, switch_lh, m.settings_control_height);
        let switch_pitch = m.form_row_height + switch_extra;
        let log = format!(
            "SETTINGS_APPEARANCE w={} cw={} loff={} label_need={} label_avail={} wp_need={} wp_avail={} wp_stacked={} switch_need={} switch_avail={} switch_lines={} switch_lh={} switch_block={} switch_extra={} switch_pitch={} switch_gap={} themes_need={} themes_avail={} themes_cols={}",
            self.w, cw, loff, label_need, loff - m.label_control_gap,
            wp_need, wp_w, wp_stacked, switch_need,
            lines.switch_label_max.round() as i32,
            switch_lines, switch_lh, switch_block, switch_extra,
            switch_pitch, switch_pitch - switch_block, themes_need,
            card_w - text_off - m.selection_padding_x, cols);
        if !self.lines_log.contains(&log) {
            println!("{}", log);
            self.lines_log.push(log);
        }
    }

    fn page_keyboard(&mut self, ctx: &cairo::Context, x: i32, cw: i32, m: &markhor_theme::Metrics, t: &Theme) {
        self.heading(ctx, x, heading_y(m), m, t, "Keyboard");
        let kv = markhor_core::read_toml_json(&markhor_core::config_file("keyboard.toml"));
        let delay = kv.get("repeat_delay").and_then(|v| v.as_i64()).unwrap_or(500);
        let rate = kv.get("repeat_rate").and_then(|v| v.as_i64()).unwrap_or(30);
        // v0.0.232: repeat delay/rate are sliders
        // (xset r rate live + keyboard.toml persist,
        // re-applied at login by markhor-session).
        let kshift = self.confirm_row(ctx, x, page_top(m), cw, m, t);
        let kbase = page_top(m) + kshift;
        self.te_slider(ctx, x, kbase, cw, "Key repeat delay",
            delay as f64, 100.0, 1000.0,
            &format!("{} ms", delay), "hslider:kb-delay", m, t);
        self.te_slider(ctx, x, kbase + m.form_row_height, cw,
            "Key repeat rate", rate as f64, 5.0, 60.0,
            &format!("{}/s", rate), "hslider:kb-rate", m, t);
        // Global shortcuts (item N8): every row is rebindable —
        // click a binding, press the new combination, and
        // markhor-wm re-grabs it live from keybindings.toml. While a
        // capture is armed, _MARKHOR_KB_CAPTURE tells markhor-wm to drop
        // its grabs so the combination reaches this window.
        let head_y = kbase + 2 * m.form_row_height + m.spacing_sm;
        let head_extra = self.standalone_row(ctx, x, head_y, cw, m, t, "Shortcuts (click a binding to change it)");
        let bindings = markhor_core::keybinds::load();
        // v0.0.160: shortcut rows go single-column
        // when label + gap + button outgrow the old
        // two-column cell (already true at the default
        // text size: 159 + 12 + 128 > 256, the label
        // painted under its button); the binding
        // button sizes to "Press a key…" and the label
        // ellipsises before it. Content scrolls.
        let lines = self.lines_geometry(ctx, m);
        let cols = lines.shortcut_cols.max(1);
        for (i, (action, label, _)) in markhor_core::keybinds::ACTIONS.iter().enumerate() {
            let col = (i as i32) % cols;
            let row = (i as i32) / cols;
            let cxp = x + col * (lines.shortcut_col_w + 8);
            let ry = head_y + m.sidebar_row_height + head_extra + row * lines.shortcut_pitch;
            markhor_render::draw_text_box_vcenter(ctx, cxp as f64, ry as f64, lines.shortcut_label_max, m.settings_control_height as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), label, false);
            let capturing = self.capture.as_deref() == Some(*action);
            let text = if capturing {
                "Press a key…".to_string()
            } else {
                bindings.get(*action).cloned().unwrap_or_default()
            };
            self.button(ctx, cxp + lines.shortcut_btn_off, ry, lines.shortcut_btn_w, &text, capturing, &format!("keybind:{}", action), m, t);
        }
        let rows = (markhor_core::keybinds::ACTIONS.len() as i32 + cols - 1) / cols;
        let ry = head_y + m.sidebar_row_height + head_extra + rows * lines.shortcut_pitch + 10;
        // Pre-existing duplicates (hand-edited file) are
        // named, never silently kept (S14-128).
        let dupes: Vec<String> = {
            let mut seen: Vec<(String, String)> = Vec::new();
            let mut out = Vec::new();
            for (a, label, _) in markhor_core::keybinds::ACTIONS {
                if let Some(b) = bindings.get(*a) {
                    if let Some((_, first)) = seen.iter()
                        .find(|(sb, _)| markhor_core::keybinds::parse_binding(sb)
                            == markhor_core::keybinds::parse_binding(b)
                            && markhor_core::keybinds::parse_binding(b).is_some())
                    {
                        out.push(format!(
                            "  {} and {} both use {} — rebind one.",
                            first, label, b));
                    } else {
                        seen.push((b.clone(), label.to_string()));
                    }
                }
            }
            out
        };
        let ry = if dupes.is_empty() { ry } else {
            self.info_lines(ctx, x, ry, &dupes, m, t) + m.spacing_sm
        };
        let reset_w = 170.max(markhor_appkit::button_width(ctx, "Restore Defaults", m));
        self.button(ctx, x, ry, reset_w, "Restore Defaults", false, "keybind-reset", m, t);
        // Item P5a: launcher creation lives one click from the
        // shortcuts page (and in the Files/desktop menus).
        let launch_w = 190.max(markhor_appkit::button_width(ctx, "Create Launcher…", m));
        self.button(ctx, x + reset_w + m.spacing_md, ry, launch_w, "Create Launcher…", false, "createlauncher", m, t);
        let note1_extra = self.note_line(ctx, x, (ry + m.form_row_height) as f64, cw, m.font_size,
            t.colors.c(&t.colors.text_secondary), m,
            "Defaults follow macOS where X11 allows: Cmd maps to Ctrl");
        self.note_line(ctx, x, (ry + m.form_row_height) as f64 + markhor_render::line_height(m, m.font_size)
            + note1_extra as f64, cw, m.font_size,
            t.colors.c(&t.colors.text_secondary), m,
            "(Moonlight, Places, screenshots) and to Super for Markpad.");
        // v0.0.214 keyboard layout/variant (xkb data,
        // selection modal with sample-row preview).
        let mut ky = ry + m.form_row_height + markhor_render::line_height(m, m.font_size) as i32
            + note1_extra + m.form_row_height;
        let snap = self.snap_for("keyboard");
        let cur_layout = snap.as_ref().map(|sn| sn.kb_layout.clone())
            .filter(|v| !v.is_empty()).unwrap_or_else(|| "us".into());
        let cur_variant = snap.as_ref()
            .map(|sn| sn.kb_variant.clone()).unwrap_or_default();
        let koff = control_col_off(ctx,
            &["Keyboard layout", "Layout variant", "Caps Lock key"],
            220, m).min((cw - 200).max(140));
        let llabel = format!("{} — change", layout_friendly(&cur_layout));
        ky += self.change_row(ctx, x, ky, cw, "Keyboard layout",
            &llabel, "modal:kb-layout", koff, m, t);
        let vlabel = format!("{} — change",
            variant_friendly(&cur_layout, &cur_variant));
        ky += self.change_row(ctx, x, ky, cw, "Layout variant",
            &vlabel, "modal:kb-variant", koff, m, t);
        ky = self.info_lines(ctx, x, ky, &[
            format!("Sample row ({}): {}", layout_friendly(&cur_layout), kb_sample_row(&cur_layout)),
            "  Applying takes effect now and is saved so the session can              re-apply it at login.".into(),
        ], m, t) + m.section_gap;
        // v0.0.232 modifier remap (Caps Lock via xmodmap).
        let caps_cur = markhor_core::read_toml_json(
            &markhor_core::config_file("keyboard.toml"))
            .get("caps_remap").and_then(|v| v.as_str())
            .unwrap_or("none").to_string();
        if snap.as_ref().map(|sn| sn.xmodmap_present).unwrap_or(false) {
            let caps_label = format!("{} — change",
                markhor_core::caps_remap_friendly(&caps_cur));
            ky += self.change_row(ctx, x, ky, cw, "Caps Lock key",
                &caps_label, "modal:caps-remap", koff, m, t);
            self.info_lines(ctx, x, ky, &[
                "  Remapping uses xmodmap and is re-applied at login.                  Other modifier swaps are not offered rather than                  half-applied.".into(),
            ], m, t);
        } else {
            self.info_lines(ctx, x, ky, &[
                "Caps Lock remapping is not available here (xmodmap                  not installed).".into(),
            ], m, t);
        }
    }

    fn about_info(&mut self) -> AboutInfo {
        if self.about_cache.is_none() {
            self.about_cache = Some(about_snapshot());
        }
        self.about_cache.clone().unwrap()
    }

    /// v0.0.228 About This Computer (audit C §2): grouped
    /// card, device header, real hardware rows, storage
    /// bar, More Info links, Copy System Report.
    fn page_about(&mut self, ctx: &cairo::Context, x: i32, cw: i32, m: &markhor_theme::Metrics, t: &Theme) {
        self.heading(ctx, x, heading_y(m), m, t, "About This Computer");
        let info = self.about_info();
        let mut y = page_top(m);
        // Header: device tile + name/model/version.
        let tile = 64;
        // Markhor logo (black circle on light, white on
        // dark); drawn monitor tile only if the asset is absent.
        if !markhor_render::draw_logo(ctx, x as f64, y as f64,
            tile as f64, t.mode == "dark") {
            let (fill, ink) = t.colors.accent_pair();
            markhor_render::fill_rounded(ctx, x as f64, y as f64,
                tile as f64, tile as f64, m.card_radius, fill);
            let _ = self.glyphs.draw(ctx, "lucide:monitor",
                x as f64 + 14.0, y as f64 + 14.0, 36.0, ink);
        }
        let hx = x + tile + m.spacing_md;
        let hw = (cw - tile - m.spacing_md).max(0) as f64;
        markhor_render::draw_text_box_vcenter(ctx, hx as f64, y as f64, hw,
            m.settings_control_height as f64, &m.font_family,
            m.heading_font_size, markhor_render::Weight::Semibold,
            t.colors.c(&t.colors.text), &info.device_name, false);
        markhor_render::draw_text_box_vcenter(ctx, hx as f64,
            (y + m.settings_control_height) as f64, hw,
            m.settings_control_height as f64, &m.font_family,
            m.font_size, markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary),
            if info.model_line == info.device_name {
                &info.os
            } else {
                &info.model_line
            }, false);
        markhor_render::draw_text_box_vcenter(ctx, hx as f64,
            (y + 2 * m.settings_control_height) as f64, hw,
            m.settings_control_height as f64, &m.font_family,
            m.font_size, markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary),
            &format!("Markhor {} by NXTSDEV · {}", markhor_core::version(), info.os), false);
        y += tile.max(3 * m.settings_control_height) + m.section_gap;
        // Hardware card.
        let mut rows: Vec<(String, String)> = vec![
            ("Chip".into(), info.chip.clone()),
            ("Memory".into(), info.memory.clone()),
        ];
        if let Some(g) = &info.graphics {
            rows.push(("Graphics".into(), g.clone()));
        }
        rows.push(("Display".into(), info.display.clone()));
        if let Some(b) = &info.battery {
            rows.push(("Battery".into(), b.clone()));
        }
        y = self.about_card(ctx, x, cw, y, &rows,
            Some(&info), m, t) + m.section_gap;
        // Actions + More Info links.
        y = self.button_flow(ctx, x, y, cw, &[
            ("Software Update…", "page:software-update", false),
            ("Storage…", "page:storage", false),
            ("Copy System Report", "about:copy-report", false),
        ], m, t) + m.spacing_sm;
        // System card.
        let mut rows2: Vec<(String, String)> = vec![
            ("Operating system".into(), info.os.clone()),
            ("Kernel".into(), info.kernel.clone()),
            ("Display server".into(), info.x_server.clone()),
            ("Markhor".into(), format!("{} (GPL-3.0-or-later)",
                markhor_core::version())),
            ("Theme".into(), format!("{} · {}",
                markhor_core::names::prettify_name(&t.name),
                match t.mode.as_str() {
                    "dark" => "Dark",
                    "high-contrast" => "High Contrast",
                    _ => "Light",
                })),
            ("Icons".into(), format!("{} · Cursors {}",
                markhor_core::names::theme_friendly(&t.icon_theme),
                markhor_core::names::theme_friendly(&t.cursor_theme))),
        ];
        if let Some(s) = &info.serial {
            rows2.push(("Serial number".into(), s.clone()));
        }
        rows2.push(("Uptime".into(), info.uptime.clone()));
        rows2.push(("User".into(), info.user.clone()));
        y = self.about_card(ctx, x, cw, y, &rows2, None, m, t)
            + m.section_gap;
        self.row_label(ctx, x, y, m, t, "More Info");
        y += m.sidebar_row_height;
        y = self.button_flow(ctx, x, y, cw, &[
            ("Displays…", "page:displays", false),
            ("Language & Region…", "page:language", false),
            ("Date & Time…", "page:date-time", false),
        ], m, t);
        self.row_label(ctx, x, y, m, t, "Licences & Credits");
        y += m.sidebar_row_height;
        y = self.info_lines(ctx, x, y, &[
            "Markhor is free software by NXTSDEV, licensed \
             GPL-3.0-or-later: you may run, study, share and \
             modify it under that licence, with no warranty.".into(),
            "  Bundled icons, glyphs, cursors and fonts keep \
             their own licences (Lucide ISC, Feather and \
             Bootstrap Icons MIT, GPL icon themes and others); \
             every asset is credited in the third-party list.".into(),
            "  Markhor is not affiliated with Apple Inc.; no \
             Apple logo, font or artwork is included.".into(),
        ], m, t) + m.spacing_sm;
        y = self.button_flow(ctx, x, y, cw, &[
            ("GPL Licence…", "about:licence", false),
            ("Third-Party Credits…", "about:credits", false),
        ], m, t);
        self.content_bottom = self.content_bottom.max(y);
    }

    /// Grouped label/value card; optional storage bar
    /// row after the value rows. Returns card bottom.
    fn about_card(&mut self, ctx: &cairo::Context, x: i32, cw: i32,
                  y: i32, rows: &[(String, String)],
                  storage: Option<&AboutInfo>,
                  m: &markhor_theme::Metrics, t: &Theme) -> i32 {
        let pad = m.card_padding;
        let row_h = m.sidebar_row_height;
        let storage_h = if storage.is_some() {
            row_h + m.spacing_sm + m.spacing_md
        } else {
            0
        };
        let label_w0 = (markhor_render::text_size(ctx, &m.font_family,
            m.font_size, markhor_render::Weight::Normal,
            "Operating system").0 as i32 + m.label_control_gap)
            .clamp(120, (cw / 2).max(120));
        let value_w = (cw - 2 * pad - label_w0).max(0) as f64;
        // 0.1.1: long values (server chip lines) wrap and
        // the row grows — never an ellipsis in About.
        let row_heights: Vec<i32> = rows.iter().map(|(_, v)| {
            let (h, lines, _) = markhor_render::wrapped_text_height(
                ctx, value_w, &m.font_family, m.font_size,
                markhor_render::Weight::Normal, v, 0);
            if lines > 1 { (h as i32 + m.spacing_md).max(row_h) } else { row_h }
        }).collect();
        let card_h = 2 * pad + row_heights.iter().sum::<i32>() + storage_h;
        markhor_render::fill_rounded(ctx, x as f64, y as f64, cw as f64,
            card_h as f64, m.card_radius,
            t.colors.c(&t.colors.surface));
        markhor_render::stroke_rounded(ctx, x as f64, y as f64, cw as f64,
            card_h as f64, m.card_radius,
            t.colors.c(&t.colors.border).with_alpha(0.55), 1.0);
        let label_w = (markhor_render::text_size(ctx, &m.font_family,
            m.font_size, markhor_render::Weight::Normal,
            "Operating system").0 as i32 + m.label_control_gap)
            .clamp(120, (cw / 2).max(120));
        let mut ry = y + pad;
        let total_rows = rows.len() + if storage.is_some() { 1 } else { 0 };
        for (i, (label, value)) in rows.iter().enumerate() {
            markhor_render::draw_text_box_vcenter(ctx, (x + pad) as f64,
                ry as f64, label_w as f64, row_h as f64,
                &m.font_family, m.font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary), label, false);
            let rh = row_heights[i];
            if rh > row_h {
                let (h, _, _) = markhor_render::wrapped_text_height(
                    ctx, (cw - 2 * pad - label_w).max(0) as f64,
                    &m.font_family, m.font_size,
                    markhor_render::Weight::Normal, value, 0);
                markhor_render::draw_text_multiline(ctx,
                    (x + pad + label_w) as f64,
                    ry as f64 + (rh as f64 - h) / 2.0,
                    (cw - 2 * pad - label_w).max(0) as f64,
                    &m.font_family, m.font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text), value, 0, false);
            } else {
                markhor_render::draw_text_box_vcenter(ctx,
                    (x + pad + label_w) as f64, ry as f64,
                    (cw - 2 * pad - label_w).max(0) as f64, row_h as f64,
                    &m.font_family, m.font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text), value, false);
            }
            ry += rh;
            if i + 1 < total_rows {
                markhor_render::set(ctx,
                    t.colors.c(&t.colors.border).with_alpha(0.5));
                ctx.rectangle((x + pad) as f64,
                    (ry - row_h / 2 + row_h / 2) as f64,
                    (cw - 2 * pad) as f64, 1.0);
                let _ = ctx.fill();
            }
        }
        if let Some(info) = storage {
            markhor_render::draw_text_box_vcenter(ctx, (x + pad) as f64,
                ry as f64, label_w as f64, row_h as f64,
                &m.font_family, m.font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary), "Storage", false);
            markhor_render::draw_text_box_vcenter(ctx,
                (x + pad + label_w) as f64, ry as f64,
                (cw - 2 * pad - label_w).max(0) as f64, row_h as f64,
                &m.font_family, m.font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text), &info.storage_line, false);
            let bar_x = x + pad + label_w;
            let bar_w = (cw - 2 * pad - label_w).max(0);
            let bar_y = ry + row_h;
            markhor_render::fill_rounded(ctx, bar_x as f64, bar_y as f64,
                bar_w as f64, m.spacing_sm as f64, m.radius_xs,
                t.colors.c(&t.colors.background));
            let fill_w = (bar_w as f64
                * (info.storage_pct.clamp(0, 100) as f64 / 100.0))
                .round();
            if fill_w > 0.0 {
                markhor_render::fill_rounded(ctx, bar_x as f64,
                    bar_y as f64, fill_w, m.spacing_sm as f64,
                    m.radius_xs, t.colors.c(&t.colors.accent));
            }
        }
        self.content_bottom = self.content_bottom.max(y + card_h);
        y + card_h
    }


    fn info_lines(&mut self, ctx: &cairo::Context, x: i32, mut y: i32, lines: &[String], m: &markhor_theme::Metrics, t: &Theme) -> i32 {
        // Lines WRAP at the content edge (the window is 800 px;
        // x already includes the sidebar) — a long probe reason
        // must never run off the window (v0.0.11 screenshot fix).
        // v0.0.160: wrap at the live window edge
        // (was a fixed 800, past the edge when narrow;
        // identical 520 at the default 800x620).
        let wrap_w = (self.w - x - m.spacing_xl).max(80) as f64;
        let lines: Vec<String> = lines.iter()
            .map(|l| collapse_line(l)).collect();
        for line in &lines {
            let col = if line.starts_with("  ") {
                t.colors.c(&t.colors.text_secondary)
            } else {
                t.colors.c(&t.colors.text)
            };
            let used = markhor_render::draw_text_multiline(ctx, x as f64, y as f64, wrap_w, &m.font_family, m.font_size, markhor_render::Weight::Normal, col, line, 0, false);
            y += used as i32 + m.paragraph_spacing;
        }
        self.content_bottom = self.content_bottom.max(y);
        y
    }

    /// v0.0.19 (A13): Tahoe grouped-card rows for the sparse
    /// info pages (Battery/Bluetooth/Users): the same info lines,
    /// inside a rounded card (card_radius + spacing tokens) with
    /// hairline separators between rows, instead of bare text on
    /// the page background. Height is measured with the exact
    /// multiline layout (drawn once under an empty clip), so the
    /// card always fits the wrapped text. Returns card bottom.
    fn grouped_info_lines(&mut self, ctx: &cairo::Context, x: i32, cw: i32, y: i32, lines: &[String], m: &markhor_theme::Metrics, t: &Theme) -> i32 {
        // v0.0.227: grouped card inner pad is
        // card_padding on all sides (was 16/12 x/y,
        // a different family from the modal's 16).
        let pad_x = m.card_padding;
        let pad_y = m.card_padding;
        let row_gap = m.spacing_sm;
        let lines_owned: Vec<String> = lines.iter()
            .map(|l| collapse_line(l)).collect();
        let lines = &lines_owned;
        let wrap_w = (cw - 2 * pad_x).max(160) as f64;
        // Measure pass (empty clip: layout only, nothing paints).
        let mut heights: Vec<i32> = Vec::new();
        ctx.save().unwrap();
        ctx.rectangle(0.0, 0.0, 0.0, 0.0);
        ctx.clip();
        for line in lines {
            let used = markhor_render::draw_text_multiline(ctx, 0.0, 0.0, wrap_w, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), line, 0, false);
            heights.push(used as i32);
        }
        ctx.restore().unwrap();
        let content_h: i32 = heights.iter().sum::<i32>() + row_gap * lines.len().saturating_sub(1) as i32;
        let card_h = content_h + 2 * pad_y;
        markhor_render::fill_rounded(ctx, x as f64, y as f64, cw as f64, card_h as f64, m.card_radius, t.colors.c(&t.colors.surface));
        markhor_render::stroke_rounded(ctx, x as f64, y as f64, cw as f64, card_h as f64, m.card_radius, t.colors.c(&t.colors.border).with_alpha(0.55), 1.0);
        let mut ry = y + pad_y;
        for (i, line) in lines.iter().enumerate() {
            let col = if line.starts_with("  ") {
                t.colors.c(&t.colors.text_secondary)
            } else {
                t.colors.c(&t.colors.text)
            };
            markhor_render::draw_text_multiline(ctx, (x + pad_x) as f64, ry as f64, wrap_w, &m.font_family, m.font_size, markhor_render::Weight::Normal, col, line, 0, false);
            ry += heights[i];
            if i + 1 < lines.len() {
                let sep_y = ry + row_gap / 2;
                markhor_render::set(ctx, t.colors.c(&t.colors.border).with_alpha(0.5));
                ctx.rectangle((x + pad_x) as f64, sep_y as f64, (cw - 2 * pad_x) as f64, 1.0);
                let _ = ctx.fill();
                ry += row_gap;
            }
        }
        self.content_bottom = self.content_bottom.max(y + card_h);
        y + card_h
    }

    /// Returns the extra height rows below must shift
    /// by when the label wraps (0 when it fits one
    /// line); sequential callers add it to their row
    /// pitch. v0.0.240: the formerly fixed-offset
    /// Accessibility / Moonlight / Menu Bar / Desktop
    /// & Dock pages reflow the same way (their wrapped
    /// second lines painted over the next row at
    /// font_size 20 / 640); v0.0.241: Lock Screen,
    /// Screen Saver, Notifications and Scrolling too
    /// ("Require password to wake" wrapped over the
    /// note at font20 / 640 and 480). Other
    /// fixed-offset switch sites still ignore it
    /// (honest gap).
    fn switch_row(&mut self, ctx: &cairo::Context, x: i32, y: i32, label: &str, on: bool, action: &str, m: &markhor_theme::Metrics, t: &Theme) -> i32 {
        // v0.0.160: the switch column shifts right
        // uniformly for the measured canonical label
        // (323 at font_size 17, column +300 -> +335)
        // instead of the label painting under it;
        // +300 at the default text size.
        let lines = self.lines_geometry(ctx, m);
        // v0.0.236: when the switch column is capped by
        // the content width (font17 narrow) the label
        // wraps instead of ellipsising ("Mac-style
        // icons for Linux ap…"); one line paints as
        // before. v0.0.239: the wrapped block is no
        // longer centred on the control span inside
        // the single-line pitch (second line nearly
        // touched the next row) — the first line stays
        // on the control line, wrapped lines flow
        // below, and the extra height is returned so
        // rows below shift (switch_wrap_layout).
        let label_w = markhor_render::text_size(ctx, &m.font_family,
            m.font_size, markhor_render::Weight::Normal, label).0;
        let mut extra = 0;
        if label_w <= lines.switch_label_max {
            self.row_label_w(ctx, x, y, lines.switch_label_max, m, t, label);
        } else {
            let (_, nlines, _) = markhor_render::wrapped_text_height(
                ctx, lines.switch_label_max, &m.font_family,
                m.font_size, markhor_render::Weight::Normal, label, 0);
            let lh = markhor_render::line_height(m, m.font_size).ceil() as i32;
            let (top_off, _, ex) = switch_wrap_layout(
                nlines, lh, m.settings_control_height);
            extra = ex;
            markhor_render::draw_text_multiline(ctx, x as f64,
                (y + top_off) as f64,
                lines.switch_label_max, &m.font_family,
                m.font_size, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text), label, 0, false);
        }
        let sx = x + lines.switch_off;
        // v0.0.215: switch glyph stays macOS 44x24, centred
        // in the (growing) control span so it stays on the
        // label's visual line at larger text.
        let ch = m.settings_control_height;
        let sy = y + (ch - 24).max(0) / 2;
        // v0.1.4 stage 2: knob + track colour ease between
        // states. A state change since the last paint of
        // this action starts the run (any write path counts);
        // first sight and motion-off are settled.
        if let Some(was) = self.switch_seen.insert(action.to_string(), on) {
            if was != on && m.animations_on() {
                self.switch_anim = Some((action.to_string(), on,
                    markhor_appkit::Entrance::named(
                        m.motion_ms(MotionKind::Page), "switch"), y, ch));
            }
        }
        let frac = match &self.switch_anim {
            Some((a, to, e, _, _)) if a == action && *to == on => {
                let p = e.progress();
                if on { p } else { 1.0 - p }
            }
            _ => if on { 1.0 } else { 0.0 },
        };
        let off_c = t.colors.c(&t.colors.text_secondary).with_alpha(0.4);
        let on_c = t.colors.c(&t.colors.accent);
        let col = Rgba(off_c.0 + (on_c.0 - off_c.0) * frac,
                       off_c.1 + (on_c.1 - off_c.1) * frac,
                       off_c.2 + (on_c.2 - off_c.2) * frac,
                       off_c.3 + (on_c.3 - off_c.3) * frac);
        markhor_render::fill_rounded(ctx, sx as f64, sy as f64, 44.0, 24.0, 12.0, col);
        let knob_x = sx as f64 + 2.0 + 20.0 * frac;
        markhor_render::fill_rounded(ctx, knob_x, (sy + 2) as f64, 20.0, 20.0, 10.0, Rgba(1.0, 1.0, 1.0, 1.0));
        self.hits.push(Hit { x: sx, y, w: 44, h: ch, action: action.to_string() });
        self.content_bottom = self.content_bottom.max(y + ch + extra);
        extra
    }

    /// v0.0.240 proof log for a reflowed fixed-offset
    /// page: token pitch, accumulated wrap extra, and
    /// the layout gap a wrapped block keeps to the
    /// next row's first line (pitch - line height,
    /// the single-line gap).
    fn log_fixed_switch(&mut self, ctx: &cairo::Context, page: &str,
                        pitch: i32, extra: i32,
                        m: &markhor_theme::Metrics) {
        let lh = markhor_render::line_height(m, m.font_size).ceil() as i32;
        let label_max = self.lines_geometry(ctx, m)
            .switch_label_max.round() as i32;
        let log = format!(
            "SETTINGS_FIXED_SWITCH page={} w={} pitch={} extra={} lh={} gap={} label_max={}",
            page, self.w, pitch, extra, lh, pitch - lh, label_max);
        if !self.lines_log.contains(&log) {
            println!("{}", log);
            self.lines_log.push(log);
        }
    }

    // ---- v0.0.229 Wallpaper page + open panel ----
    // macOS shape: large desktop preview at the root's
    // exact aspect (menu-bar + Dock mock over the exact
    // mode result), mode segmented control, scope,
    // thumbnail grid (Recents / Built-in / Your Pictures
    // / Colours & Gradients). Selecting only previews;
    // Set writes wallpapers.toml v2 (the same store the
    // WM, lock and saver read); Cancel writes nothing.

    fn wp_state_string(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}x{}",
            self.wp_sel.as_ref().map(|s| s.key()).unwrap_or_default(),
            self.wp_scope_all,
            self.wp_space,
            self.wp_pending
                .as_ref()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default(),
            self.wp_root.0,
            self.wp_root.1
        )
    }

    /// Refresh Space + root size from the live session
    /// (entering the page, Set, panel open).
    fn wp_refresh_context(&mut self) {
        self.wp_space = markhor_x11::current_desktop(&self.conn, 0);
        let (rw, rh) = markhor_x11::screen_size(&self.conn, 0);
        if rw > 0 && rh > 0 {
            self.wp_root = (rw as i32, rh as i32);
        }
    }

    fn wp_live(&self) -> (markhor_theme::wallpaper::Store, markhor_theme::wallpaper::Spec) {
        let store = markhor_theme::wallpaper::Store::load();
        let live = store.effective(self.wp_space, &self.theme.theme);
        (store, live)
    }

    fn wp_current_sel(&self) -> markhor_theme::wallpaper::Spec {
        if let Some(sel) = &self.wp_sel {
            return sel.clone();
        }
        let store = markhor_theme::wallpaper::Store::load();
        store.stored(self.wp_space, &self.theme.theme)
    }

    /// One decoded wallpaper source, downscaled to
    /// WP_SOURCE_MAX_PX, LRU-cached per file+mtime
    /// (see wp_sources). Returns the ORIGINAL size
    /// too: Centre/Tile layout is 1:1 against the
    /// real image, only the pixels are preview-scale.
    fn wp_source(&mut self, path: &std::path::Path)
        -> Option<(i32, i32, cairo::ImageSurface)>
    {
        let mtime = std::fs::metadata(path).and_then(|md| md.modified()).ok();
        if let Some(i) = self.wp_sources.iter()
            .position(|(p, mt, _)| p == path && *mt == mtime)
        {
            let entry = self.wp_sources.remove(i);
            let hit = entry.2.clone();
            self.wp_sources.push(entry);
            return hit;
        }
        self.wp_sources.retain(|(p, _, _)| p != path);
        let decoded = markhor_render::load_image_surface(path).map(|full| {
            let (ow, oh) = (full.width(), full.height());
            let (sw, sh) = wp_source_size(ow, oh);
            if (sw, sh) == (ow, oh) {
                return (ow, oh, full);
            }
            let surf = markhor_render::new_surface(sw, sh);
            if let Ok(ctx) = cairo::Context::new(&surf) {
                ctx.scale(sw as f64 / ow.max(1) as f64,
                          sh as f64 / oh.max(1) as f64);
                let _ = ctx.set_source_surface(&full, 0.0, 0.0);
                ctx.source().set_filter(cairo::Filter::Good);
                let _ = ctx.paint();
            }
            surf.flush();
            (ow, oh, surf)
        });
        println!("SETTINGS_WP_DECODE path={} sources={}",
                 path.file_name().map(|n| n.to_string_lossy().to_string())
                     .unwrap_or_default(),
                 self.wp_sources.len() + 1);
        self.wp_sources.push((path.to_path_buf(), mtime, decoded.clone()));
        while self.wp_sources.len() > WP_SOURCE_CACHE {
            self.wp_sources.remove(0);
        }
        decoded
    }

    /// Cached exact-layout surface for preview/tiles:
    /// the shared geometry at the rect size (band
    /// paints reuse it). Image sources come from the
    /// downscaled wp_sources cache, so a new rect size
    /// — every step of an animated maximise — is one
    /// cairo scale, never a full-res re-decode.
    fn wp_surface(
        &mut self,
        spec: &markhor_theme::wallpaper::Spec,
        w: i32,
        h: i32,
        t: &Theme,
    ) -> Option<cairo::ImageSurface> {
        let resolved = spec.resolved_for_mode(&t.mode);
        let key = format!(
            "wp-surf|{}|{}x{}|{}x{}|{}",
            resolved.key(),
            w,
            h,
            self.wp_root.0,
            self.wp_root.1,
            t.colors.wallpaper_fallback
        );
        if let Some(hit) = self.thumb_cache.get(&key) {
            return hit.clone();
        }
        if self.thumb_cache.len() > 240 {
            self.thumb_cache.clear();
        }
        let surf = cairo::ImageSurface::create(cairo::Format::ARgb32, w.max(1), h.max(1)).ok()?;
        {
            let ctx = cairo::Context::new(&surf).ok()?;
            // Solids/gradients keep the shared renderer;
            // images lay out through the same shared
            // markhor_theme::wallpaper::layout (rect for
            // Fill/Fit/Stretch, root for Centre/Tile —
            // exactly paint_wallpaper_preview's split)
            // but paint the cached downscaled source.
            match &resolved.source {
                markhor_theme::wallpaper::Source::Image { file } => {
                    use markhor_theme::wallpaper::Mode;
                    let fallback = resolved.bg.as_deref()
                        .unwrap_or(&t.colors.wallpaper_fallback);
                    markhor_render::set(&ctx, Rgba::rgb(fallback));
                    ctx.rectangle(0.0, 0.0, w as f64, h as f64);
                    let _ = ctx.fill();
                    let source = markhor_theme::wallpaper_path(file)
                        .and_then(|p| self.wp_source(&p));
                    if let Some((ow, oh, src)) = source {
                        let (tw, th) = if matches!(resolved.mode,
                            Mode::Fill | Mode::Fit | Mode::Stretch)
                        {
                            (w as f64, h as f64)
                        } else {
                            (self.wp_root.0.max(1) as f64,
                             self.wp_root.1.max(1) as f64)
                        };
                        let l = markhor_theme::wallpaper::layout(
                            resolved.mode, ow as f64, oh as f64, tw, th);
                        let (iw, ih) = (src.width() as f64, src.height() as f64);
                        let (dw, dh) = (l.w * w as f64, l.h * h as f64);
                        if iw >= 1.0 && ih >= 1.0 && dw >= 0.5 && dh >= 0.5 {
                            let _ = ctx.save();
                            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
                            ctx.clip();
                            ctx.translate(l.x * w as f64, l.y * h as f64);
                            ctx.scale(dw / iw, dh / ih);
                            if l.tile {
                                let pattern = cairo::SurfacePattern::create(&src);
                                pattern.set_extend(cairo::Extend::Repeat);
                                pattern.set_filter(cairo::Filter::Good);
                                let _ = ctx.set_source(&pattern);
                                ctx.rectangle(-l.x * w as f64 * iw / dw,
                                              -l.y * h as f64 * ih / dh,
                                              w as f64 * iw / dw,
                                              h as f64 * ih / dh);
                                let _ = ctx.fill();
                            } else {
                                let _ = ctx.set_source_surface(&src, 0.0, 0.0);
                                ctx.source().set_filter(cairo::Filter::Good);
                                let _ = ctx.paint();
                            }
                            let _ = ctx.restore();
                        }
                    }
                }
                _ => {
                    markhor_render::paint_wallpaper_preview(
                        &ctx, &resolved, t, 0.0, 0.0,
                        w as f64, h as f64,
                        self.wp_root.0 as f64, self.wp_root.1 as f64,
                    );
                }
            }
        }
        self.thumb_cache.insert(key, Some(surf.clone()));
        Some(surf)
    }

    fn page_wallpaper(&mut self, ctx: &cairo::Context, x: i32, cw: i32, m: &markhor_theme::Metrics, t: &Theme) {
        use markhor_theme::wallpaper::{Mode, Source};
        let (store, live) = self.wp_live();
        let sel = self.wp_current_sel();
        let resolved = sel.resolved_for_mode(&t.mode);
        let shift = content_viewport(self.w, self.h, self.eff_sidebar_w(m), m).offset
            - self.content_scroll;
        let mut y = page_top(m);

        // Desktop preview at root aspect, bounded so the
        // controls stay reachable without scrolling.
        let (rw, rh) = (self.wp_root.0.max(1), self.wp_root.1.max(1));
        let mut pw = cw;
        let mut ph = (pw * rh / rw).max(60);
        // Cap so mode/scope/Set stay above the fold in
        // a workarea-height window (572 in the proof).
        if ph > 210 {
            ph = 210;
            pw = (ph * rw / rh).min(cw);
        }
        let px = x + (cw - pw) / 2;
        if let Some(surf) = band_visible(self.paint_band, y, ph)
            .then(|| self.wp_surface(&sel, pw, ph, t)).flatten() {
            let _ = ctx.save();
            markhor_render::rounded_rect(ctx, px as f64, y as f64, pw as f64, ph as f64, m.radius_md);
            ctx.clip();
            let _ = ctx.set_source_surface(&surf, px as f64, y as f64);
            let _ = ctx.paint();
            // Menu-bar mock (panel tokens, scaled).
            let scale = pw as f64 / rw as f64;
            let bar_h = ((m.panel_height as f64 * scale).round() as i32).clamp(12, 30);
            markhor_render::set(ctx, t.colors.c(&t.colors.surface).with_alpha(0.82));
            ctx.rectangle(px as f64, y as f64, pw as f64, bar_h as f64);
            let _ = ctx.fill();
            let fs = (m.panel_font_size * scale).clamp(7.0, 12.0);
            markhor_render::draw_text_box_vcenter(ctx, (px + m.spacing_sm) as f64, y as f64,
                (pw / 2) as f64, bar_h as f64, &m.font_family, fs,
                markhor_render::Weight::Semibold, t.colors.c(&t.colors.text),
                "Minder   File   Edit   View", false);
            markhor_render::draw_text_box_vcenter(ctx, (px + pw - 90) as f64, y as f64,
                (90 - m.spacing_sm) as f64, bar_h as f64, &m.font_family, fs,
                markhor_render::Weight::Normal, t.colors.c(&t.colors.text),
                "9:41 AM", false);
            // Dock mock (dock tokens, scaled).
            let icon = ((m.dock_icon_size as f64 * scale).round() as i32).clamp(14, 40);
            let dock_w = icon * 7 + m.spacing_sm * 8;
            let dock_h = icon + m.spacing_sm * 2;
            let dock_x = px + (pw - dock_w) / 2;
            let dock_y = y + ph - dock_h - m.spacing_sm;
            markhor_render::fill_rounded(ctx, dock_x as f64, dock_y as f64,
                dock_w as f64, dock_h as f64, m.dock_radius.min(16.0),
                t.colors.c(&t.colors.surface).with_alpha(0.72));
            markhor_render::stroke_rounded(ctx, dock_x as f64, dock_y as f64,
                dock_w as f64, dock_h as f64, m.dock_radius.min(16.0),
                t.colors.c(&t.colors.border).with_alpha(0.7), 1.0);
            for i in 0..7 {
                let ix = dock_x + m.spacing_sm + i * (icon + m.spacing_sm);
                let iy = dock_y + m.spacing_sm;
                markhor_render::fill_rounded(ctx, ix as f64, iy as f64,
                    icon as f64, icon as f64, m.radius_sm,
                    t.colors.c(&t.colors.accent).with_alpha(0.55));
            }
            let _ = ctx.restore();
            markhor_render::stroke_rounded(ctx, px as f64, y as f64, pw as f64, ph as f64,
                m.radius_md, t.colors.c(&t.colors.border), 1.0);
        }
        let preview_rect = (px, y + shift, pw, ph);
        y += ph + m.spacing_sm;

        // Caption: name, mode, size, scope status.
        let dims = match &resolved.source {
            Source::Image { file } => markhor_theme::wallpaper_path(file)
                .and_then(|p| markhor_render::image_dimensions(&p))
                .map(|(w, h)| format!("{} × {}", w, h))
                .unwrap_or_default(),
            Source::Solid { .. } => "Solid colour".to_string(),
            Source::Gradient { .. } => "Gradient".to_string(),
        };
        let scope_note = if store.has_override(self.wp_space) {
            format!("Place {} has its own wallpaper", self.wp_space + 1)
        } else {
            "Same on all Places".to_string()
        };
        let caption = format!(
            "{} · {}{}{}",
            resolved.label(),
            sel.mode.label(),
            if dims.is_empty() { String::new() } else { format!(" · {}", dims) },
            format!(" · {}", scope_note)
        );
        markhor_render::draw_text_box(ctx, x as f64, y as f64, cw as f64,
            &m.font_family, m.small_font_size, markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary), &caption, false);
        y += markhor_render::line_height(m, m.small_font_size).ceil() as i32 + m.spacing_md;

        // Mode segmented control (image sources only;
        // solid/gradient fill the screen by definition).
        let is_image = matches!(sel.source, Source::Image { .. });
        let mut mode_xy: Vec<String> = Vec::new();
        if is_image {
            let buttons: Vec<(&str, bool, &str, i32)> = Mode::ALL
                .iter()
                .map(|mode| {
                    (
                        mode.short_label(),
                        sel.mode == *mode,
                        match mode {
                            Mode::Fill => "wp:mode:fill",
                            Mode::Fit => "wp:mode:fit",
                            Mode::Stretch => "wp:mode:stretch",
                            Mode::Center => "wp:mode:center",
                            Mode::Tile => "wp:mode:tile",
                        },
                        72,
                    )
                })
                .collect();
            let hits_before = self.hits.len();
            let extra = self.segmented_row(ctx, x, y, cw, "Fill", &buttons, m, t);
            for hit in self.hits.iter().skip(hits_before) {
                if let Some(mode) = hit.action.strip_prefix("wp:mode:") {
                    mode_xy.push(format!(
                        "{}@{},{},{},{}",
                        mode,
                        hit.x + hit.w / 2,
                        hit.y + hit.h / 2 + shift,
                        hit.w,
                        hit.h
                    ));
                }
            }
            y += m.form_row_height + extra;
            // Background surround for Fit/Centre: Auto is
            // the wallpaper_fallback token, swatches pin
            // a colour on the spec.
            if matches!(sel.mode, Mode::Fit | Mode::Center) {
                self.row_label(ctx, x, y, m, t, "Background");
                let sw_step = 26 + m.spacing_sm;
                let mut bx = x + 130;
                let auto_sel = sel.bg.is_none();
                markhor_render::fill_rounded(ctx, bx as f64, y as f64, 26.0, 22.0,
                    m.radius_sm, Rgba::rgb(&t.colors.wallpaper_fallback));
                markhor_render::stroke_rounded(ctx, bx as f64, y as f64, 26.0, 22.0,
                    m.radius_sm,
                    if auto_sel { t.colors.c(&t.colors.accent) } else { t.colors.c(&t.colors.border) },
                    if auto_sel { 2.0 } else { 1.0 });
                self.hits.push(Hit { x: bx, y, w: 26, h: 22, action: "wp:bg:auto".into() });
                bx += sw_step;
                for (_, hex) in markhor_theme::wallpaper::SOLIDS.iter().take(8) {
                    let active = sel.bg.as_deref()
                        .map(|b| b.eq_ignore_ascii_case(hex)).unwrap_or(false);
                    markhor_render::fill_rounded(ctx, bx as f64, y as f64, 26.0, 22.0,
                        m.radius_sm, Rgba::rgb(hex));
                    markhor_render::stroke_rounded(ctx, bx as f64, y as f64, 26.0, 22.0,
                        m.radius_sm,
                        if active { t.colors.c(&t.colors.accent) } else { t.colors.c(&t.colors.border) },
                        if active { 2.0 } else { 1.0 });
                    self.hits.push(Hit { x: bx, y, w: 26, h: 22,
                        action: format!("wp:bg:{}", hex) });
                    bx += sw_step;
                    if bx + 26 > x + cw {
                        break;
                    }
                }
                y += m.form_row_height;
            }
        } else {
            let extra = self.note_line(ctx, x, y as f64, cw, m.small_font_size,
                t.colors.c(&t.colors.text_secondary), m,
                "Solid colours and gradients always fill the screen, so there is no fill mode to choose.");
            y += m.form_row_height + extra;
        }

        // Scope + Set/Cancel/Add Photo.
        let extra = self.segmented_row(ctx, x, y, cw, "Apply to", &[
            ("All Places", self.wp_scope_all, "wp:scope:all", 110),
            ("This Place", !self.wp_scope_all, "wp:scope:this", 110),
        ], m, t);
        y += m.form_row_height + extra;
        let dirty = resolved.key() != live.key()
            || (self.wp_scope_all && store.has_override(self.wp_space))
            || (!self.wp_scope_all && !store.has_override(self.wp_space));
        let flow_y = y;
        y = self.button_flow(ctx, x, y, cw, &[
            ("Set Wallpaper", "wp:set", dirty),
            ("Cancel", "wp:cancel", false),
            ("Add Photo…", "wp:add", false),
        ], m, t);
        let xy_of = |hits: &[Hit], a: &str| hits.iter().rev()
            .find(|h| h.action == a)
            .map(|h| (h.x + h.w / 2, h.y + h.h / 2 + shift))
            .unwrap_or((x, flow_y));
        let set_xy = xy_of(&self.hits, "wp:set");
        let cancel_xy = xy_of(&self.hits, "wp:cancel");
        let add_xy = xy_of(&self.hits, "wp:add");
        if is_image {
            // Only a real pair gets a switch: Aurora, or a
            // picture with a chosen dark counterpart.
            // Highlands ships one image, so it offers the
            // chooser instead of a dead toggle.
            if sel.is_builtin_pair() || sel.dark_file.is_some() {
                y += m.form_row_height + self.switch_row(ctx, x, y, "Change with Light/Dark",
                    sel.change_with_appearance, "wp:pair", m, t);
                if sel.dark_file.is_some() {
                    y = self.button_flow(ctx, x, y, cw, &[
                        ("Change Dark Picture…", "wp:dark-pick", false),
                        ("Remove Dark Picture", "wp:dark-clear", false),
                    ], m, t);
                }
            } else {
                y = self.info_lines(ctx, x, y, &[
                    "This picture has no dark version yet. Choose \
                     one and it will change with Light/Dark.".into(),
                ], m, t) + m.spacing_sm;
                y = self.button_flow(ctx, x, y, cw,
                    &[("Choose Dark Picture…", "wp:dark-pick", false)], m, t);
            }
        }
        // Batch 7 dynamic wallpaper toggle (day/night pair
        // by local time; per-Place overrides still win).
        {
            let dyn_on = store.dynamic.enabled;
            y += m.form_row_height + self.switch_row(ctx, x, y,
                "Dynamic wallpaper (day/night)", dyn_on, "wp:dynamic", m, t);
            if dyn_on {
                y = self.info_lines(ctx, x, y, &[format!(
                    "Day: {} from {:02}:{:02} \u{b7} Night: {} from {:02}:{:02}. Edit [dynamic] in wallpapers.toml for other pictures/times.",
                    store.dynamic.day_file, store.dynamic.day_start / 60, store.dynamic.day_start % 60,
                    store.dynamic.night_file, store.dynamic.night_start / 60, store.dynamic.night_start % 60)], m, t)
                    + m.spacing_sm;
            }
        }
        let extra = self.note_line(ctx, x, y as f64, cw, m.small_font_size,
            t.colors.c(&t.colors.text_secondary), m,
            "One wallpaper for this display. Per-display wallpapers and Span need a multi-display model Markhor does not have yet.");
        y += m.sidebar_row_height + extra;

        // Thumbnail grid sections.
        let tiles = wp_tiles(&store);
        let gap = m.spacing_md;
        let cols = (cw / 150).clamp(2, 4);
        let tile_w = ((cw - (cols - 1) * gap) / cols).max(80);
        let tile_h = (tile_w * rh / rw).clamp(48, 140);
        let label_h = markhor_render::line_height(m, m.small_font_size).ceil() as i32 + m.spacing_xs;
        let mut tile_xy: Vec<String> = Vec::new();
        let mut tile_sections: Vec<String> = Vec::new();
        let mut section = "";
        let mut col = 0;
        let mut row_y = y;
        for (idx, (sec, spec)) in tiles.iter().enumerate() {
            if *sec != section {
                if col != 0 {
                    row_y += tile_h + label_h + gap;
                    col = 0;
                }
                section = sec;
                markhor_render::draw_text_box(ctx, x as f64, row_y as f64, cw as f64,
                    &m.font_family, m.small_font_size, markhor_render::Weight::Semibold,
                    t.colors.c(&t.colors.text_secondary),
                    &section.to_uppercase(), false);
                row_y += markhor_render::line_height(m, m.small_font_size).ceil() as i32
                    + m.spacing_sm;
            }
            let tx = x + col * (tile_w + gap);
            // Tiles preview with the selected mode so Fit
            // bars / Tile seams are honest in the grid.
            let mut tile_spec = spec.clone();
            if matches!(tile_spec.source, Source::Image { .. }) {
                tile_spec.mode = sel.mode;
                tile_spec.bg = sel.bg.clone();
                // 0.1.3: a tile shows its OWN file. Resolving
                // the light/dark pair here painted the Aurora
                // Dark tile with the light image (and ticked
                // both), caught in the gallery capture; the
                // big preview still resolves, as the desktop
                // will.
                tile_spec.change_with_appearance = false;
            }
            // Band culling: a tile no band pixel can show
            // is laid out and hit-tested below, but its
            // surface/ring/label are not painted (and its
            // image not decoded) until it scrolls in.
            // Every band runs this whole painter, so the
            // unculled grid cost ~14x the gallery per
            // wheel notch.
            if band_visible(self.paint_band, row_y, tile_h + label_h) {
            if let Some(surf) = self.wp_surface(&tile_spec, tile_w, tile_h, t) {
                let _ = ctx.save();
                markhor_render::rounded_rect(ctx, tx as f64, row_y as f64,
                    tile_w as f64, tile_h as f64, m.radius_sm);
                ctx.clip();
                let _ = ctx.set_source_surface(&surf, tx as f64, row_y as f64);
                let _ = ctx.paint();
                let _ = ctx.restore();
            }
            // Exact tile only (0.1.3): resolved-pair matching
            // ringed and ticked both Aurora tiles at once.
            let selected = spec.key() == sel.key();
            let is_live = spec.key() == live.key();
            markhor_render::stroke_rounded(ctx, tx as f64, row_y as f64,
                tile_w as f64, tile_h as f64, m.radius_sm,
                if selected { t.colors.c(&t.colors.accent) } else { t.colors.c(&t.colors.border) },
                if selected { 2.5 } else { 1.0 });
            if is_live {
                let bx = tx + tile_w - 22;
                let by = row_y + 4;
                let (fill, ink) = t.colors.accent_pair();
                ctx.arc((bx + 9) as f64, (by + 9) as f64, 9.0, 0.0, std::f64::consts::TAU);
                markhor_render::set(ctx, fill);
                let _ = ctx.fill();
                markhor_render::draw_text_box_vcenter(ctx, bx as f64, by as f64, 18.0, 18.0,
                    &m.font_family, m.small_font_size, markhor_render::Weight::Semibold,
                    ink, "✓", true);
            }
            markhor_render::draw_text_box(ctx, tx as f64, (row_y + tile_h + m.spacing_xs) as f64,
                tile_w as f64, &m.font_family, m.small_font_size,
                markhor_render::Weight::Normal, t.colors.c(&t.colors.text),
                &spec.label(), false);
            }
            self.hits.push(Hit { x: tx, y: row_y, w: tile_w, h: tile_h + label_h,
                action: format!("wp:sel:{}", idx) });
            tile_sections.push(format!(
                "{}:{}:{}", idx, sec.replace(' ', "_"),
                spec.label().replace(' ', "_")));
            tile_xy.push(format!(
                "{}:{}@{},{},{},{}",
                idx,
                spec.label().replace(' ', "_"),
                tx + tile_w / 2,
                row_y + tile_h / 2 + shift,
                tile_w,
                tile_h
            ));
            col += 1;
            if col >= cols {
                col = 0;
                row_y += tile_h + label_h + gap;
            }
        }
        if col != 0 {
            row_y += tile_h + label_h + gap;
        }
        self.content_bottom = self.content_bottom.max(row_y);

        let mut ctrl_xy: Vec<String> = Vec::new();
        for hit in &self.hits {
            if hit.action.starts_with("wp:bg:")
                || hit.action.starts_with("wp:scope:")
                || hit.action == "wp:pair"
            {
                ctrl_xy.push(format!(
                    "{}@{},{},{},{}",
                    hit.action,
                    hit.x + hit.w / 2,
                    hit.y + hit.h / 2 + shift,
                    hit.w,
                    hit.h
                ));
            }
        }
        let line = format!(
            "SETTINGS_WALLPAPER_PAGE preview={},{},{},{} root={}x{} space={} scope={} sel={} mode={} live={} dirty={} set_xy={},{} cancel_xy={},{} add_xy={},{} modes=[{}] ctrls=[{}] tiles=[{}] sections=[{}]",
            preview_rect.0, preview_rect.1, preview_rect.2, preview_rect.3,
            rw, rh, self.wp_space,
            if self.wp_scope_all { "all" } else { "this" },
            resolved.key(), sel.mode.as_str(), live.key(), dirty,
            set_xy.0, set_xy.1, cancel_xy.0, cancel_xy.1, add_xy.0, add_xy.1,
            mode_xy.join(";"), ctrl_xy.join(";"), tile_xy.join(";"), tile_sections.join(";")
        );
        if line != self.wp_log {
            self.wp_log = line.clone();
            println!("{}", line);
        }
    }

    fn wp_dispatch(&mut self, action: &str) {
        use markhor_theme::wallpaper::{Mode, Scope};
        let mut sel = self.wp_current_sel();
        if let Some(mode) = action.strip_prefix("wp:mode:") {
            sel.mode = Mode::parse(mode);
            self.status = format!("Preview: {}", sel.mode.label());
            self.wp_sel = Some(sel);
        } else if let Some(idx) = action.strip_prefix("wp:sel:") {
            let store = markhor_theme::wallpaper::Store::load();
            let tiles = wp_tiles(&store);
            if let Some((_, spec)) = idx.parse::<usize>().ok().and_then(|i| tiles.get(i)) {
                let mut next = spec.clone();
                // Keep the fill choice across pictures
                // (macOS behaviour); pairing follows the
                // picture (Aurora pair vs fixed custom).
                next.mode = sel.mode;
                next.bg = sel.bg.clone();
                self.wp_pending = None;
                self.wp_sel = Some(next);
                self.status = format!("Preview: {}", spec.label());
            }
        } else if let Some(bg) = action.strip_prefix("wp:bg:") {
            sel.bg = if bg == "auto" { None } else { Some(bg.to_string()) };
            self.wp_sel = Some(sel);
        } else if action == "wp:pair" {
            if sel.is_builtin_pair() || sel.dark_file.is_some() {
                sel.change_with_appearance = !sel.change_with_appearance;
                self.status = if sel.change_with_appearance {
                    "Changes with Light/Dark — press Set Wallpaper".into()
                } else { "Same picture in Light and Dark — press Set Wallpaper".into() };
            }
            self.wp_sel = Some(sel);
        } else if action == "wp:dynamic" {
            let mut store = markhor_theme::wallpaper::Store::load();
            store.dynamic.enabled = !store.dynamic.enabled;
            let on = store.dynamic.enabled;
            match store.save() {
                Ok(()) => self.status = format!("Dynamic wallpaper {}", if on { "on — day/night by local time" } else { "off" }),
                Err(e) => self.status = format!("Could not save wallpaper: {}", e),
            }
            self.wp_sel = Some(sel);
        } else if action == "wp:dark-clear" {
            sel.dark_file = None;
            sel.change_with_appearance = false;
            self.wp_sel = Some(sel);
            self.status = "Dark picture removed — press Set Wallpaper".into();
        } else if action == "wp:dark-pick" {
            let home = markhor_core::home_dir();
            let start = if home.join("Pictures").is_dir() {
                home.join("Pictures") } else { home };
            let mut spec = markhor_appkit::PanelSpec::open_file(
                "Choose a Dark Picture", start);
            spec.extensions = markhor_theme::wallpaper::IMAGE_EXTS
                .iter().map(|e| e.to_string()).collect();
            spec.filter_label = "Images".into();
            spec.choose_label = "Choose".into();
            self.panel_purpose = 6;
            self.panel = Some(markhor_appkit::OpenPanel::new(spec));
            self.log_panel();
        } else if action == "wp:scope:all" {
            self.wp_scope_all = true;
        } else if action == "wp:scope:this" {
            self.wp_scope_all = false;
        } else if action == "wp:add" {
            self.open_wallpaper_panel();
            return;
        } else if action == "wp:cancel" {
            // Cancel writes nothing: selection, pending
            // own image and scope reset to live.
            self.wp_sel = None;
            self.wp_pending = None;
            self.wp_scope_all = true;
            self.status = "Wallpaper unchanged".into();
            println!("SETTINGS_WALLPAPER_CANCEL");
        } else if action == "wp:set" {
            self.wp_refresh_context();
            // Register a pending own image only now, on
            // Set — panel Choose + page Cancel must stay
            // byte-exact.
            if let Some(pending) = self.wp_pending.clone() {
                match markhor_theme::wallpaper::register_image(&pending) {
                    Ok(name) => {
                        sel.source = markhor_theme::wallpaper::Source::Image { file: name };
                    }
                    Err(e) => {
                        self.status = format!("Wallpaper failed: {}", e);
                        self.draw();
                        return;
                    }
                }
            }
            let scope = if self.wp_scope_all { Scope::AllSpaces } else { Scope::ThisSpace };
            match markhor_theme::wallpaper::Store::load().apply(sel.clone(), scope, self.wp_space) {
                Ok(()) => {
                    self.wp_pending = None;
                    self.wp_sel = Some(sel.clone());
                    let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "reload-wallpaper"}));
                    self.status = format!(
                        "Wallpaper {} set for {}",
                        sel.label(),
                        if self.wp_scope_all { "all Places" } else { "this Place" }
                    );
                    println!(
                        "SETTINGS_WALLPAPER_SET spec={} scope={} space={}",
                        sel.key(),
                        if self.wp_scope_all { "all" } else { "this" },
                        self.wp_space
                    );
                }
                Err(e) => self.status = format!("Wallpaper failed: {}", e),
            }
        }
        self.draw();
    }

    // ---- open panel hosting ----

    fn log_panel(&mut self) {
        if let Some(panel) = &self.panel {
            let line = panel.log_line(self.w, self.h, &self.theme.metrics);
            if line != self.panel_log {
                self.panel_log = line.clone();
                println!("SETTINGS_{}", line);
            }
        }
    }

    fn open_wallpaper_panel(&mut self) {
        self.wp_refresh_context();
        let home = markhor_core::home_dir();
        let start = if home.join("Pictures").is_dir() {
            home.join("Pictures")
        } else {
            home.clone()
        };
        let mut spec = markhor_appkit::PanelSpec::open_file("Choose a Picture", start);
        spec.extensions = markhor_theme::wallpaper::IMAGE_EXTS
            .iter()
            .map(|e| e.to_string())
            .collect();
        spec.filter_label = "Images".into();
        spec.choose_label = "Choose".into();
        let wallpapers = markhor_core::config_dir().join("wallpapers");
        if wallpapers.is_dir() {
            spec.extra_place = Some(("Wallpapers".into(), wallpapers));
        }
        self.panel_purpose = 0;
        self.panel = Some(markhor_appkit::OpenPanel::new(spec));
        self.log_panel();
        self.draw();
    }

    fn open_theme_panel(&mut self, export: bool) {
        let home = markhor_core::home_dir();
        let start = if home.join("Documents").is_dir() {
            home.join("Documents")
        } else {
            home
        };
        let mut spec = markhor_appkit::PanelSpec::open_file(
            if export { "Export Theme" } else { "Import Theme" },
            start,
        );
        spec.extensions = vec!["toml".into()];
        spec.filter_label = "Theme files (.toml)".into();
        if export {
            spec.kind = markhor_appkit::PanelKind::SaveFile;
            spec.save_name = "my-theme.toml".into();
            spec.choose_label = "Export".into();
            self.panel_purpose = 1;
        } else {
            spec.choose_label = "Import".into();
            self.panel_purpose = 2;
        }
        self.panel = Some(markhor_appkit::OpenPanel::new(spec));
        self.log_panel();
        self.draw();
    }

    fn open_avatar_panel(&mut self) {
        let home = markhor_core::home_dir();
        let start = if home.join("Pictures").is_dir() {
            home.join("Pictures")
        } else { home };
        let mut spec = markhor_appkit::PanelSpec::open_file(
            "Choose a Picture", start);
        spec.extensions = markhor_theme::wallpaper::IMAGE_EXTS
            .iter().map(|e| e.to_string()).collect();
        spec.filter_label = "Images".into();
        spec.choose_label = "Choose".into();
        self.panel_purpose = 3;
        self.panel = Some(markhor_appkit::OpenPanel::new(spec));
        self.log_panel();
        self.draw();
    }

    fn panel_outcome(&mut self, outcome: Option<markhor_appkit::PanelOutcome>) {
        match outcome {
            None => {}
            Some(markhor_appkit::PanelOutcome::Cancelled) => {
                // Byte-exact: no config, no copy, no
                // export file, status/selection untouched
                // apart from the log line.
                self.panel = None;
                println!("SETTINGS_PANEL_CANCEL purpose={}", self.panel_purpose);
            }
            Some(markhor_appkit::PanelOutcome::Chosen(path)) => {
                self.panel = None;
                match self.panel_purpose {
                    0 => {
                        // Preview only; registration waits
                        // for Set.
                        let mut sel = self.wp_current_sel();
                        sel.source = markhor_theme::wallpaper::Source::Image {
                            file: path.to_string_lossy().to_string(),
                        };
                        sel.change_with_appearance = false;
                        sel.dark_file = None;
                        self.wp_pending = Some(path.clone());
                        self.wp_sel = Some(sel);
                        self.status = format!(
                            "Preview: {}",
                            path.file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_default()
                        );
                        println!("SETTINGS_PANEL_CHOOSE purpose=wallpaper path={}", path.display());
                    }
                    1 => {
                        if let Some(parent) = path.parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        let name = Theme::load().name.clone();
                        match std::fs::write(&path, export_preset_text(&name)) {
                            Ok(()) => {
                                self.status = format!("Theme exported to {}", path.display());
                                println!("SETTINGS_TE_EXPORT {}", path.display());
                            }
                            Err(e) => self.status = format!("Export failed: {}", e),
                        }
                    }
                    3 => {
                        if markhor_render::load_image_surface(&path).is_none() {
                            self.status =
                                "That file is not a readable image".into();
                        } else {
                            let face = std::path::PathBuf::from(
                                std::env::var("HOME")
                                    .unwrap_or_default()).join(".face");
                            match std::fs::copy(&path, &face) {
                                Ok(_) => {
                                    self.status =
                                        "Picture updated (~/.face)".into();
                                    println!(
                                        "SETTINGS_PANEL_CHOOSE purpose=avatar path={}",
                                        path.display());
                                    self.snap_request("users", true);
                                    self.host_epoch =
                                        self.host_epoch.wrapping_add(1);
                                }
                                Err(e) => {
                                    self.status = format!(
                                        "Could not save picture: {}", e);
                                }
                            }
                        }
                    }
                    6 => {
                        if markhor_render::load_image_surface(&path).is_none() {
                            self.status = "That file is not a readable image".into();
                        } else {
                            let mut sel = self.wp_current_sel();
                            sel.dark_file = Some(
                                path.to_string_lossy().to_string());
                            sel.change_with_appearance = true;
                            self.wp_sel = Some(sel);
                            self.status = "Dark picture chosen — press Set Wallpaper".into();
                            println!("SETTINGS_WP_DARK {}", path.display());
                        }
                    }
                    4 | 5 => {
                        if markhor_render::load_image_surface(&path).is_none() {
                            self.status = "That file is not a readable image".into();
                        } else {
                            let key = if self.panel_purpose == 4 { "avatar_image" } else { "wallpaper_image" };
                            self.cfg_set("login.toml", key,
                                serde_json::json!(path.to_string_lossy().to_string()));
                            self.status = if self.panel_purpose == 4 {
                                "Login picture updated".into()
                            } else { "Login wallpaper updated".into() };
                            println!("SETTINGS_LOGIN_IMAGE key={} path={}", key, path.display());
                        }
                    }
                    _ => match std::fs::read_to_string(&path) {
                        Ok(text) => {
                            self.te_snapshot_take();
                            match apply_preset_text(&text) {
                                Ok(name) => {
                                    self.status = format!(
                                        "Imported {} from {} (Revert undoes this)",
                                        name,
                                        path.display()
                                    );
                                    println!("SETTINGS_TE_IMPORT {}", name);
                                }
                                Err(e) => {
                                    self.status = format!("Import rejected, theme unchanged: {}", e);
                                    println!("SETTINGS_TE_IMPORT_FAIL {}", e);
                                }
                            }
                        }
                        Err(e) => self.status = format!("Import file unreadable: {}", e),
                    },
                }
            }
        }
        self.log_panel();
        self.draw();
    }

    fn panel_press(&mut self, x: i32, y: i32, detail: u8) {
        let m = self.theme.metrics.clone();
        let (w, h) = (self.w, self.h);
        let outcome = self
            .panel
            .as_mut()
            .and_then(|p| p.press(x, y, detail, w, h, &m));
        self.panel_outcome(outcome);
    }

    fn panel_key(&mut self, detail: u8, state: u16) {
        if let Some(key) = self.key_decode(detail, state) {
            let cmd = state & 64 != 0 && state & 4 != 0;
            let m = self.theme.metrics.clone();
            let (w, h) = (self.w, self.h);
            let outcome = self
                .panel
                .as_mut()
                .and_then(|p| p.key(&key, cmd, w, h, &m));
            self.panel_outcome(outcome);
        }
    }

    fn page_placeholder(&mut self, ctx: &cairo::Context, x: i32, cw: i32, m: &markhor_theme::Metrics, t: &Theme, id: &str) {
        let label = PAGES.iter().find(|(p, _, _)| *p == id).map(|(_, l, _)| *l).unwrap_or(id);
        self.heading(ctx, x, heading_y(m), m, t, label);
        match id {
            "motion" => {
                // Motion & Animation (v0.0.7): every control writes a
                // metrics token the WM reads live — animation speed
                // scales the minimise/restore animation, Reduce
                // Motion makes transitions instant.
                // v0.0.238: measured rows (STATUS
                // v0.0.237 gap). Animation speed and
                // Frame rate go through segmented_row
                // (button needs measured, "120 fps"
                // whole at font17; stacks when narrow,
                // dy shifts everything below); the
                // duration steppers use
                // motion_stepper_layout. Default
                // geometry unchanged (dy 0, two
                // columns, cell 260).
                // v0.1.4 (owner: "no option to set its
                // transparency and animation scale and speed,
                // add animations to everything again"): the
                // global contract every component reads —
                // animations_enabled, animation SPEED slider
                // (1/animation_scale; the old segmented control
                // labelled the raw duration multiplier "speed",
                // so 2x made the shell SLOWER), and
                // animation_intensity (travel/scale/bounce
                // amount). Reduce Motion stays the accessibility
                // choice below; either stops motion.
                let pitch = m.form_row_height;
                let mut yy = page_top(m);
                let e = self.switch_row(ctx, x, yy, "Animations", m.animations_enabled, "motion-enabled", m, t);
                yy += pitch + e;
                self.te_slider(ctx, x, yy, cw, "Animation speed", m.animation_speed(),
                    0.25, 3.0, &format!("{:.2}\u{d7}", m.animation_speed()), "hslider:anim-speed", m, t);
                yy += pitch;
                self.te_slider(ctx, x, yy, cw, "Animation intensity", m.animation_intensity,
                    0.0, 1.5, &format!("{:.0}%", m.animation_intensity * 100.0), "hslider:anim-intensity", m, t);
                yy += pitch;
                let mut dy = yy - 108;
                self.switch_row(ctx, x, 108 + dy, "Reduce Motion", m.reduce_motion, "motion-reduce", m, t);
                // v0.0.28 Performance profile: Auto = reduced
                // effects when software/remote-rendered (RDP),
                // Full = always full, Reduced = always reduced.
                // Writes performance_mode; every shell component
                // reads it via Metrics::reduced_performance.
                self.row_label(ctx, x, 152 + dy, m, t, "Performance");
                // v0.0.212: selection modal with a
                // description preview per mode.
                let perf_label = match m.performance_mode.as_str() {
                    "full" => "Full \u{2014} change",
                    "reduced" => "Reduced \u{2014} change",
                    _ => "Auto \u{2014} change",
                };
                let (ptw, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, perf_label);
                let pbw = ((ptw as i32) + 28).clamp(150, (cw - 200).max(150));
                self.button(ctx, x + 200, 152 + dy, pbw, perf_label, false, "modal:perf", m, t);
                // v0.0.19 split motion tokens: each surface class
                // has its own duration; show the EFFECTIVE values
                // (token \u{d7} animation_scale, 0 under Reduce Motion)
                // instead of the single legacy animation_ms.
                // v0.0.151 Frame rate: full-profile compositor/
                // animation pacing cap (frame_fps token; the
                // reduced profile keeps remote_frame_fps).
                // Writes frame_fps; markhor-wm paces paints to
                // Metrics::frame_interval_ms.
                dy += self.segmented_row(ctx, x, 196 + dy, cw,
                    "Frame rate",
                    &[("30 fps", m.frame_fps == 30, "frame-fps:30", 76),
                      ("60 fps", m.frame_fps == 60, "frame-fps:60", 76),
                      ("120 fps", m.frame_fps == 120, "frame-fps:120", 76)],
                    m, t);
                {
                    let fy = 240 + dy;
                    dy += self.info_lines(ctx, x, fy, &[
                        "  60 and 120 fps apply locally. In Auto or \
                         Reduced, RDP and no-compositor sessions \
                         are capped at 30 fps — choose Performance: \
                         Full to lift that cap.".into(),
                    ], m, t) + m.spacing_sm - fy;
                }
                // Wrapped when narrow (ellipsised at
                // font17/640 before); extra shifts grid.
                dy += self.standalone_row(ctx, x, 240 + dy, cw, m, t,
                    "Durations by surface (base token, \u{b1}20 ms)");
                // v0.0.214: steppers write the split
                // metrics tokens directly (effective =
                // base x animation_scale, 0 under Reduce
                // Motion \u{2014} shown beside each stepper).
                let kinds: [(&str, MotionKind, &str, u64); 11] = [
                    ("Minimise", MotionKind::Minimise, "minimise_animation_ms", m.minimise_animation_ms),
                    ("Markpad", MotionKind::Markpad, "launchpad_animation_ms", m.launchpad_animation_ms),
                    ("Popover", MotionKind::Popover, "popover_animation_ms", m.popover_animation_ms),
                    ("Menu", MotionKind::Menu, "menu_animation_ms", m.menu_animation_ms),
                    ("Banner", MotionKind::Banner, "banner_animation_ms", m.banner_animation_ms),
                    ("Mission Deck", MotionKind::MissionDeck, "mission_control_animation_ms", m.mission_control_animation_ms),
                    ("Moonlight", MotionKind::Moonlight, "spotlight_animation_ms", m.spotlight_animation_ms),
                    ("Control Hub", MotionKind::ControlHub, "control_center_animation_ms", m.control_center_animation_ms),
                    ("Window", MotionKind::Window, "window_animation_ms", m.window_animation_ms),
                    ("Places", MotionKind::Workspace, "workspace_animation_ms", m.workspace_animation_ms),
                    ("Page", MotionKind::Page, "page_animation_ms", m.page_animation_ms),
                ];
                let label_w = kinds.iter()
                    .map(|(label, _, _, _)| markhor_render::text_size(ctx,
                        &m.font_family, m.small_font_size,
                        markhor_render::Weight::Normal, label).0.ceil() as i32)
                    .max().unwrap_or(0);
                let value_w = kinds.iter()
                    .map(|(_, kind, _, base)| markhor_render::text_size(ctx,
                        &m.font_family, m.small_font_size,
                        markhor_render::Weight::Semibold,
                        &format!("{}\u{2192}{} ms", base, m.motion_ms(*kind)))
                        .0.ceil() as i32)
                    .max().unwrap_or(0);
                let lay = motion_stepper_layout(kinds.len() as i32, cw, label_w, value_w,
                    m.spacing_xs, m.spacing_sm, m.settings_control_height);
                // Frame-rate row geometry for the proof
                // log, recomputed with the same pure
                // layout segmented_row paints with.
                let frame_ink = markhor_render::text_size(ctx, &m.font_family,
                    m.font_size, markhor_render::Weight::Normal, "120 fps")
                    .0.ceil() as i32;
                let frame_needs: Vec<i32> = ["30 fps", "60 fps", "120 fps"]
                    .iter().map(|b| markhor_render::text_size(ctx,
                        &m.font_family, m.font_size,
                        markhor_render::Weight::Normal, b).0.ceil() as i32
                        + 2 * m.spacing_xs.max(0)).collect();
                let frame_lay = segmented_layout(cw, 200,
                    markhor_render::text_size(ctx, &m.font_family, m.font_size,
                        markhor_render::Weight::Normal, "Frame rate")
                        .0.ceil() as i32,
                    &[76, 76, 76], &frame_needs,
                    m.spacing_sm, m.label_control_gap);
                let log = format!(
                    "SETTINGS_MOTION w={} cw={} cols={} rows={} cell={} label_w={} label_col={} value_w={} value_box={} end={} pitch={} frame_ink={} frame_btn={} frame_end={}",
                    self.w, cw, lay.cols, lay.rows, lay.cell,
                    label_w, lay.label_col, value_w, lay.value_box,
                    lay.end, lay.pitch, frame_ink,
                    frame_lay.cells[2].2, frame_lay.end_off);
                if !self.lines_log.contains(&log) {
                    println!("{}", log);
                    self.lines_log.push(log);
                }
                let grid_top = 276 + dy;
                for (i, (label, kind, token, base)) in kinds.iter().enumerate() {
                    let cxp = x + (i as i32 % lay.cols) * lay.col_pitch;
                    let ry = grid_top + (i as i32 / lay.cols) * lay.pitch;
                    markhor_render::draw_text_box_vcenter(ctx, cxp as f64, ry as f64,
                        lay.label_col as f64, m.settings_control_height as f64, &m.font_family, m.small_font_size,
                        markhor_render::Weight::Normal,
                        t.colors.c(&t.colors.text_secondary), label, false);
                    self.button(ctx, cxp + lay.minus_off, ry, 26, "\u{2212}", false,
                        &format!("host:motion-dur:{}:-", token), m, t);
                    markhor_render::draw_text_box_vcenter(ctx, (cxp + lay.value_off) as f64,
                        ry as f64, lay.value_box as f64, m.settings_control_height as f64, &m.font_family, m.small_font_size,
                        markhor_render::Weight::Semibold, t.colors.c(&t.colors.text),
                        &format!("{}\u{2192}{} ms", base, m.motion_ms(*kind)), true);
                    self.button(ctx, cxp + lay.plus_off, ry, 26, "+", false,
                        &format!("host:motion-dur:{}:+", token), m, t);
                }
                let note = if m.reduce_motion {
                    "Reduce Motion is on — every duration above is instant.".to_string()
                } else {
                    format!("Base duration → effective at {:.2}× animation speed; steppers apply live.", m.animation_speed())
                };
                let mut py = self.info_lines(ctx, x, grid_top + lay.rows * lay.pitch + 8, &[note], m, t)
                    + m.spacing_sm;
                // Live preview: a box ping-pongs across a
                // track in the Minimise effective duration
                // (min 120 ms so it stays visible); Reduce
                // Motion parks it at the end, instant.
                self.row_label(ctx, x, py, m, t, "Preview (Minimise duration)");
                py += m.sidebar_row_height;
                let track_w = cw.max(120);
                markhor_render::fill_rounded(ctx, x as f64, py as f64, track_w as f64,
                    36.0, m.radius_sm, t.colors.c(&t.colors.surface));
                markhor_render::stroke_rounded(ctx, x as f64, py as f64, track_w as f64,
                    36.0, m.radius_sm, t.colors.c(&t.colors.border), 1.0);
                let dur = m.motion_ms(MotionKind::Minimise).max(120) as f64;
                let phase = if !m.animations_on() { 1.0 } else {
                    let tms = self.motion_start.elapsed().as_millis() as f64;
                    let cyc = (tms % (2.0 * dur)) / dur;
                    if cyc <= 1.0 { cyc } else { 2.0 - cyc }
                };
                // Ease in-out so speed reads like the shell's.
                let eased = phase * phase * (3.0 - 2.0 * phase);
                let box_w = 44.0;
                let bx = x as f64 + m.spacing_sm as f64
                    + eased * m.effective_intensity().min(1.0) * (track_w as f64 - 2.0 * m.spacing_sm as f64 - box_w).max(0.0);
                markhor_render::fill_rounded(ctx, bx, py as f64 + 6.0, box_w, 24.0,
                    m.control_radius, t.colors.c(&t.colors.accent));
                ctx.arc(x as f64 + track_w as f64 - m.spacing_sm as f64 - 6.0,
                    py as f64 + 18.0, 5.0, 0.0, std::f64::consts::TAU);
                markhor_render::set(ctx, t.colors.c(&t.colors.text_secondary));
                let _ = ctx.fill();
                self.content_bottom = self.content_bottom.max(py + 36);
            }
            "desktop-dock" => {
                let dv = markhor_core::read_toml_json(&markhor_core::config_file("dock.toml"));
                let size = dv.get("icon_size").and_then(|v| v.as_i64()).unwrap_or(m.dock_icon_size as i64);
                let magn = dv.get("magnification").and_then(|v| v.as_bool()).unwrap_or(false);
                let showr = dv.get("show_running").and_then(|v| v.as_bool()).unwrap_or_else(|| dock_default("show_running"));
                let hide = dv.get("autohide").and_then(|v| v.as_bool()).unwrap_or(false);
                self.row_label(ctx, x, page_top(m), m, t, "Dock icon size");
                let doff = control_col_off(ctx,
                    &["Dock icon size", "Minimise effect"], 300, m)
                    .min((cw - 200).max(160));
                self.stepper_at(ctx, x + doff, page_top(m),
                    &format!("{} px", size), "dock-size:-", "dock-size:+", m, t);
                // v0.0.240: sequential reflow — token
                // form pitch (was literal 44) plus each
                // switch row's wrap extra shifts every
                // row below ("Show recent apps in Dock"
                // wrapped over Auto-hide delay at
                // font_size 20 / 640).
                let pitch = m.form_row_height;
                let mut shift = pitch - 44;
                let mut extra = 0;
                let e = self.switch_row(ctx, x, 108 + shift, "Magnification", magn, "dock:magnification", m, t);
                extra += e; shift += pitch - 44 + e;
                // v0.1.4 (owner: Dock "too slow and shuttering
                // and no option to set its transparency and
                // animation scale and speed"): opacity,
                // magnification SIZE, Dock motion speed,
                // auto-hide speed, launch bounce + its speed.
                // All shared metrics tokens the Dock reads live
                // (dock_alpha / dock_magnification /
                // dock_animation_ms / dock_autohide_animation_ms
                // / dock_bounce / dock_bounce_ms); speeds are
                // shown as speeds (designed ms / token ms).
                // Without a compositor X11 has no alpha, so
                // opacity blends the card toward the wallpaper
                // colour there — said plainly in the status.
                {
                    let mut sy = 152 + shift;
                    let alpha = m.effective_dock_alpha(t.colors.surface_alpha);
                    self.te_slider(ctx, x, sy, cw, "Dock opacity", alpha * 100.0,
                        35.0, 100.0, &format!("{:.0}%", alpha * 100.0), "hslider:dock-opacity", m, t);
                    sy += pitch;
                    self.te_slider(ctx, x, sy, cw, "Magnification size", m.dock_magnification * 100.0,
                        10.0, 100.0, &format!("+{:.0}%", m.dock_magnification * 100.0), "hslider:dock-mag", m, t);
                    sy += pitch;
                    let ds = 120.0 / m.dock_animation_ms.max(1) as f64;
                    self.te_slider(ctx, x, sy, cw, "Dock motion speed", ds,
                        0.25, 3.0, &format!("{:.2}\u{d7}", ds), "hslider:dock-speed", m, t);
                    sy += pitch;
                    let hs = 240.0 / m.dock_autohide_animation_ms.max(1) as f64;
                    self.te_slider(ctx, x, sy, cw, "Auto-hide speed", hs,
                        0.25, 3.0, &format!("{:.2}\u{d7}", hs), "hslider:dock-hide-speed", m, t);
                    sy += pitch;
                    let e = self.switch_row(ctx, x, sy, "Launch bounce", m.dock_bounce, "dock-bounce", m, t);
                    extra += e; sy += pitch + e;
                    let bs = 600.0 / m.dock_bounce_ms.max(1) as f64;
                    self.te_slider(ctx, x, sy, cw, "Bounce speed", bs,
                        0.25, 3.0, &format!("{:.2}\u{d7}", bs), "hslider:dock-bounce-speed", m, t);
                    shift += 6 * pitch + e;
                    let log = format!("SETTINGS_DOCK_MOTION alpha={:.2} mag={:.2} dock_ms={} hide_ms={} bounce={} bounce_ms={}",
                        alpha, m.dock_magnification, m.dock_animation_ms,
                        m.dock_autohide_animation_ms, m.dock_bounce, m.dock_bounce_ms);
                    if !self.lines_log.contains(&log) {
                        println!("{}", log);
                        self.lines_log.push(log);
                    }
                }
                let e = self.switch_row(ctx, x, 152 + shift, "Show running apps", showr, "dock:show_running", m, t);
                extra += e; shift += pitch - 44 + e;
                let e = self.switch_row(ctx, x, 196 + shift, "Automatically hide", hide, "dock:autohide", m, t);
                extra += e; shift += pitch - 44 + e;
                // v0.0.246 (owner order): the Dock is a
                // floating OVERLAY by default — windows use
                // the full area below the menu bar in both
                // auto-hide modes. This opt-in brings back
                // the reserved band; markhor-wm polls dock.toml
                // and re-lays maximised windows live.
                let reserve = dv.get("reserve_space").and_then(|v| v.as_bool()).unwrap_or(false);
                let e = self.switch_row(ctx, x, 240 + shift, "Reserve space for Dock", reserve, "dock:reserve_space", m, t);
                extra += e; shift += pitch + e;
                // S4-003/S2-030 cross-batch: tokens existed
                // (dock.toml show_indicators, wm.toml
                // desktop_icons) with no Settings control.
                let indicators = dv.get("show_indicators").and_then(|v| v.as_bool()).unwrap_or(true);
                let e = self.switch_row(ctx, x, 240 + shift, "Show indicators for open applications", indicators, "dock:show_indicators", m, t);
                extra += e; shift += pitch + e;
                let desk_icons = markhor_core::read_toml_json(&markhor_core::config_file("wm.toml"))
                    .get("desktop_icons").and_then(|v| v.as_bool()).unwrap_or(true);
                let e = self.switch_row(ctx, x, 240 + shift, "Show icons on the desktop", desk_icons, "desktop-icons", m, t);
                extra += e; shift += pitch + e;
                let pos_extra = self.standalone_row(ctx, x, 240 + shift, cw, m, t, "Position: Bottom only for now — drag the Dock's top edge to resize it");
                // v0.0.9 (item F): minimise effect, recents, auto-hide
                // delay, hot corners — all live-read by their
                // consumers (markhor-wm / markhor-dock) from the same files.
                let minfx = dv.get("minimise_effect").and_then(|v| v.as_str()).unwrap_or("scale").to_string();
                let show_recents = dv.get("show_recents").and_then(|v| v.as_bool()).unwrap_or_else(|| dock_default("show_recents"));
                let hide_delay = dv.get("autohide_delay_ms").and_then(|v| v.as_i64()).unwrap_or(0);
                self.row_label(ctx, x, 276 + pos_extra + shift, m, t, "Minimise effect");
                // v0.0.212: selection modal with a
                // diagram + description preview (was
                // click-to-cycle).
                let minfx_label = match minfx.as_str() {
                    "slide" => "Slide — change",
                    "genie" => "Magic Lamp — change",
                    _ => "Scale — change",
                };
                let (mtw, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, minfx_label);
                let mbw = ((mtw as i32) + 28).clamp(140, (cw - doff).max(140));
                self.button(ctx, x + doff, 276 + pos_extra + shift, mbw, minfx_label, false, "modal:minfx", m, t);
                let e = self.switch_row(ctx, x, 316 + pos_extra + shift, "Show recent apps in Dock", show_recents, "dock:show_recents", m, t);
                extra += e; shift += e;
                let show_stack = dv.get("show_stack").and_then(|v| v.as_bool()).unwrap_or_else(|| dock_default("show_stack"));
                let e = self.switch_row(ctx, x, 360 + pos_extra + shift, "Downloads stack in Dock", show_stack, "dock:show_stack", m, t);
                extra += e; shift += 44 + e;
                // v0.0.162: value box widens for the
                // measured widest value, + shifts with
                // it (autohide_layout); default exact.
                let ah_meas = |text: &str| -> i32 {
                    markhor_render::text_size(ctx, &m.font_family, m.font_size,
                        markhor_render::Weight::Normal, text).0.ceil() as i32
                };
                let (ah_start, ah_value_off, ah_value_max, ah_plus_off, _) =
                    autohide_layout(cw, ah_meas("Auto-hide delay"),
                        ah_meas("2.00 s"), m.spacing_xs, m.spacing_sm,
                        m.label_control_gap);
                self.row_label_w(ctx, x, 356 + pos_extra + shift,
                    (ah_start - m.label_control_gap).max(0) as f64, m, t,
                    "Auto-hide delay");
                self.button(ctx, x + ah_start, 356 + pos_extra + shift, 30, "−", false, "dockhide:-", m, t);
                markhor_render::draw_text_box_vcenter(ctx, (x + ah_value_off) as f64, (356 + pos_extra + shift) as f64, ah_value_max as f64, m.settings_control_height as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &format!("{:.2} s", hide_delay as f64 / 1000.0), true);
                self.button(ctx, x + ah_plus_off, 356 + pos_extra + shift, 30, "+", false, "dockhide:+", m, t);
                let hot_extra = self.standalone_row(ctx, x, 404 + pos_extra + shift, cw, m, t, "Hot Edges (move the pointer into a corner)");
                let cv = markhor_core::read_toml_json(&markhor_core::config_file("corners.toml"));
                let corner_label = |k: &str| -> String {
                    match cv.get(k).and_then(|v| v.as_str()).unwrap_or("none") {
                        "mission-control" => "Mission Deck".into(),
                        "launchpad" => "Markpad".into(),
                        "notification-center" => "Notice Center".into(),
                        "lock-screen" => "Lock Screen".into(),
                        "show-desktop" => "Show Desktop".into(),
                        _ => "Off".into(),
                    }
                };
                self.button(ctx, x, 432 + pos_extra + hot_extra + shift, 200, &format!("Top-left: {}", corner_label("top_left")), false, "modal:corner:tl", m, t);
                self.button(ctx, x + 212, 432 + pos_extra + hot_extra + shift, 200, &format!("Top-right: {}", corner_label("top_right")), false, "modal:corner:tr", m, t);
                let hot_y = 470 + pos_extra + hot_extra + shift;
                self.button(ctx, x, hot_y, 200, &format!("Bottom-left: {}", corner_label("bottom_left")), false, "modal:corner:bl", m, t);
                self.button(ctx, x + 212, hot_y, 200, &format!("Bottom-right: {}", corner_label("bottom_right")), false, "modal:corner:br", m, t);
                // Desktop Widgets (owner order 2026-12-17:
                // "add options in settings to disable /
                // enable desktop widgets"), where macOS puts
                // them. One master switch plus one switch per
                // card, all writing widgets.toml through the
                // shared model markhor-widgets polls live —
                // cards appear or disappear on the click, and
                // the selection survives the master switch
                // and the next login. Appended below Hot
                // Edges so every existing row keeps its y;
                // the page scrolls to it (content_bottom /
                // hits grow with the rows). Same switch_row
                // and token pitch as the Dock switches above:
                // labels wrap and rows below shift by the
                // wrap extra at large text / narrow widths,
                // the switch column never leaves the card.
                // Choices stay editable while the master is
                // off (the status line says why no card
                // appeared) rather than painting dead rows.
                let wcfg = markhor_core::widgets::WidgetsConfig::load();
                let mut wy = hot_y + m.settings_control_height + m.section_gap;
                let heading_y = wy;
                let mut wextra = self.standalone_row(ctx, x, wy, cw, m, t, "Desktop Widgets");
                wy += m.sidebar_row_height + wextra;
                let master_y = wy;
                let e = self.switch_row(ctx, x, wy, "Show desktop widgets", wcfg.enabled, "widgets:enabled", m, t);
                wextra += e;
                wy += pitch + e;
                let first_y = wy;
                let mut last_y = wy;
                for (kind, label) in markhor_core::widgets::KINDS {
                    last_y = wy;
                    let e = self.switch_row(ctx, x, wy, label, wcfg.is_selected(kind), &format!("widgets:kind:{}", kind), m, t);
                    wextra += e;
                    wy += pitch + e;
                }
                // Note one spacing_md under the last control,
                // not a whole empty form row below it.
                let note_y = wy - (pitch - m.settings_control_height).max(0) + m.spacing_md;
                self.note_line(ctx, x, note_y as f64, cw, m.small_font_size,
                    t.colors.c(&t.colors.text_secondary), m,
                    "Changes apply immediately and are kept for your next login. Turning desktop widgets off keeps these choices.");
                {
                    let lines = self.lines_geometry(ctx, m);
                    let log = format!(
                        "SETTINGS_WIDGETS_GEOM w={} cw={} pitch={} heading_y={} master_y={} first_y={} last_y={} note_y={} extra={} switch_off={} switch_end={} label_max={} enabled={} selected={}",
                        self.w, cw, pitch, heading_y, master_y, first_y,
                        last_y, note_y, wextra, lines.switch_off,
                        lines.switch_off + 44,
                        lines.switch_label_max.round() as i32,
                        wcfg.enabled, wcfg.selected.join(","));
                    if !self.lines_log.contains(&log) {
                        println!("{}", log);
                        self.lines_log.push(log);
                    }
                }
                self.log_fixed_switch(ctx, "desktop-dock", pitch, extra + wextra, m);
            }
            "notifications" => {
                // Per-app notification switches (v0.0.9): DND plus
                // one switch per app markhor-notify has seen; consumers
                // read notify.toml live.
                let nv = markhor_core::read_toml_json(&markhor_core::config_file("notify.toml"));
                let dnd = nv.get("dnd").and_then(|v| v.as_bool()).unwrap_or(false);
                let disabled: Vec<String> = nv
                    .get("disabled_apps")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                    .unwrap_or_default();
                // v0.0.241: DND / per-app wrap extra
                // shifts rows below (a long app name
                // wrapped tight to the next row at
                // font20 / 480).
                let mut extra = self.switch_row(ctx, x, page_top(m), "Do Not Disturb", dnd, "notif-dnd", m, t);
                let list_top = NOTIF_TOP + extra;
                let seen: Vec<String> = seen_notify_apps();
                let mut end_y = list_top;
                if seen.is_empty() {
                    self.info_lines(ctx, x, list_top, &[
                        "No app has sent a notification yet.".to_string(),
                        "When one does, it appears here with its own switch.".to_string(),
                    ], m, t);
                    end_y = list_top + 2 * notif_pitch(m);
                } else {
                    // v0.0.94: scroll in row units in the same
                    // 9-row viewport; the offset is clamped
                    // here so a shorter app list (or a shorter
                    // window) cannot strand it, and only the
                    // visible rows carry switch hits.
                    let visible = notif_visible_rows(self.h, &self.theme.metrics);
                    self.notif_scroll = self.notif_scroll.clamp(0, notif_max_off(self.h, seen.len(), &self.theme.metrics));
                    let off = self.notif_scroll as usize;
                    let mut y = list_top;
                    for app in seen.iter().skip(off).take(visible as usize) {
                        let on = !disabled.iter().any(|d| d == app);
                        let e = self.switch_row(ctx, x, y, app, on, &format!("notif-app:{}", app), m, t);
                        extra += e;
                        y += notif_pitch(&m) + e;
                    }
                    end_y = y;
                    if self.notif_scrollbar_shown(m) {
                        if let Some(sb) = notif_scrollbar(x, cw, self.h, seen.len(), self.notif_scroll, &self.theme.metrics) {
                            markhor_render::fill_rounded(ctx, sb.track_x as f64, sb.thumb_y as f64, 6.0, sb.thumb_h as f64, m.radius_xs, t.colors.c(&t.colors.text_secondary).with_alpha(0.7));
                        }
                    }
                }
                // v0.0.232: below the list, never over the
                // DND switch.
                let tw = markhor_appkit::button_width(ctx,
                    "Send Test Notification", m).max(200);
                self.button(ctx, x, end_y + m.spacing_sm, tw,
                    "Send Test Notification", false, "host:notif-test",
                    m, t);
                self.log_fixed_switch(ctx, "notifications",
                    notif_pitch(m), extra, m);
            }
            "spotlight" => {
                // Moonlight category toggles (v0.0.9): markhor-search
                // reads search.toml on every query.
                let sv = markhor_core::read_toml_json(&markhor_core::config_file("search.toml"));
                let on = |k: &str| sv.get(k).and_then(|v| v.as_bool()).unwrap_or(true);
                // v0.0.240: sequential reflow (token
                // form pitch + wrap extra); "Calculator
                // & Conversions" wrapped over the note
                // at font_size 20 / 640.
                let pitch = m.form_row_height;
                let mut shift = 0;
                let mut extra = 0;
                let e = self.switch_row(ctx, x, page_top(m), "Applications", on("apps"), "spot:apps", m, t);
                extra += e; shift += pitch - 44 + e;
                let e = self.switch_row(ctx, x, 108 + shift, "Files & Notes", on("files"), "spot:files", m, t);
                extra += e; shift += pitch - 44 + e;
                let e = self.switch_row(ctx, x, 152 + shift, "Calculator & Conversions", on("calculator"), "spot:calc", m, t);
                extra += e; shift += pitch - 44 + e;
                let e = self.switch_row(ctx, x, 196 + shift, "Dictionary", on("dictionary"), "spot:dictionary", m, t);
                extra += e; shift += pitch - 44 + e;
                let e = self.switch_row(ctx, x, 240 + shift, "System Actions", on("actions"), "spot:actions", m, t);
                extra += e; shift += pitch - 44 + e;
                let e = self.switch_row(ctx, x, 284 + shift, "Clipboard History", on("clipboard"), "spot:clipboard", m, t);
                extra += e; shift += pitch - 44 + e;
                // Batch 10 local clipboard history privacy
                // controls (clipboard.toml, read live by
                // markhor-clipboard). No phone sync exists:
                // no companion app, pairing or transport.
                let clip_cfg = markhor_core::clipboard::Config::load();
                let clip_count = markhor_core::clipboard::History::load().entries.len();
                let e = self.switch_row(ctx, x, 328 + shift, "Record Clipboard History", clip_cfg.enabled, "clip-history", m, t);
                extra += e; shift += pitch - 44 + e;
                let e = self.switch_row(ctx, x, 372 + shift, "Pause Clipboard History", clip_cfg.paused, "clip-pause", m, t);
                extra += e; shift += pitch - 44 + e;
                self.button(ctx, x, 416 + shift, 260,
                    &format!("Clear Clipboard History ({})", clip_count),
                    false, "clip-clear", m, t);
                self.info_lines(ctx, x, 468 + shift, &[
                    "Moonlight shows these result kinds; changes apply to the next search. File search matches names and text contents.".to_string(),
                    "Clipboard history is local text only (newest 50, owner-only file). Search Moonlight for \u{201c}clipboard\u{201d} to recall an entry.".to_string(),
                    "Phone clipboard sync and phone notifications are not available: Markhor has no phone companion app, pairing or transport, so nothing here pretends to sync.".to_string(),
                ], m, t);
                self.log_fixed_switch(ctx, "spotlight", pitch, extra, m);
            }
            "network" => self.page_network(ctx, x, cw, m, t),
            "bluetooth" => self.page_bluetooth(ctx, x, cw, m, t),
            "sound" => self.page_sound(ctx, x, cw, m, t),
            "displays" => self.page_displays(ctx, x, cw, m, t),
            "mouse" => self.page_mouse(ctx, x, cw, m, t),
            "panel-items" => {
                // Item P7: Menu Bar items — panel.toml, read live
                // by markhor-panel on its per-second refresh.
                let pv = markhor_core::read_toml_json(&markhor_core::config_file("panel.toml"));
                let getb = |k: &str, d: bool| pv.get(k).and_then(|v| v.as_bool()).unwrap_or(d);
                // v0.0.240: sequential reflow (token
                // form pitch + wrap extra), rows below
                // shift by the accumulated amount.
                let pitch = m.form_row_height;
                let mut shift = 0;
                let mut extra = 0;
                let e = self.switch_row(ctx, x, page_top(m), "Battery", getb("show_battery", true), "panelitem:show_battery", m, t);
                extra += e; shift += pitch - 44 + e;
                let e = self.switch_row(ctx, x, 108 + shift, "Wi-Fi", getb("show_wifi", true), "panelitem:show_wifi", m, t);
                extra += e; shift += pitch - 44 + e;
                // S5-030: the panel always honoured
                // show_bluetooth; Settings never offered it.
                let e = self.switch_row(ctx, x, 152 + shift, "Bluetooth", getb("show_bluetooth", true), "panelitem:show_bluetooth", m, t);
                extra += e; shift += pitch - 44 + e;
                let e = self.switch_row(ctx, x, 196 + shift, "Sound", getb("show_sound", true), "panelitem:show_sound", m, t);
                extra += e; shift += pitch - 44 + e;
                let e = self.switch_row(ctx, x, 240 + shift, "Moonlight button", getb("show_spotlight", true), "panelitem:show_spotlight", m, t);
                extra += e; shift += pitch - 44 + e;
                let e = self.switch_row(ctx, x, 284 + shift, "Control Hub button", getb("show_control_center", true), "panelitem:show_control_center", m, t);
                extra += e; shift += pitch - 44 + e;
                let e = self.switch_row(ctx, x, 328 + shift, "Clock seconds", getb("clock_seconds", false), "panelitem:clock_seconds", m, t);
                extra += e; shift += pitch - 44 + e;
                self.row_label(ctx, x, 372 + shift, m, t, "Clock format");
                let is24 = getb("clock_24h", true);
                let poff = control_col_off(ctx,
                    &["Clock format", "Menu bar opacity"], 300, m)
                    .min((cw - 240).max(160));
                self.button_flow(ctx, x + poff, 372 + shift,
                    (cw - poff).max(80), &[
                        ("24-hour", "panelclock:24", is24),
                        ("12-hour", "panelclock:12", !is24),
                    ], m, t);
                // Item P4: menu-bar opacity (metrics panel_alpha;
                // 0 = the theme's own translucency).
                self.row_label(ctx, x, 416 + shift, m, t, "Menu bar opacity");
                let pa = if m.panel_alpha > 0.0 { format!("{}%", (m.panel_alpha * 100.0).round() as i32) } else { "Theme".to_string() };
                let sw = self.stepper_at(ctx, x + poff, 416 + shift, &pa,
                    "panelalpha:-", "panelalpha:+", m, t);
                if m.panel_alpha > 0.0 {
                    self.button_flow(ctx, x + poff + sw + m.spacing_sm,
                        416 + shift, (cw - poff - sw).max(80),
                        &[("Use Theme", "panelalpha:theme", false)], m, t);
                }
                self.info_lines(ctx, x, 416 + shift + pitch, &[
                    "  Without a compositor (for example over RDP) \
                     the menu bar blends toward the wallpaper colour.".into(),
                ], m, t);
                self.log_fixed_switch(ctx, "panel-items", pitch, extra, m);
            }
            "scrolling" => {
                // Scrolling & Pagination (v0.0.8): shared scroll
                // tokens honoured by Markpad, Files, Settings,
                // Photos and Notice Center — one model, no
                // per-app one-offs.
                // v0.0.162: segmented rows size/shift/
                // wrap from measured labels (see
                // segmented_layout); rows below shift
                // by any wrapped extra height.
                let mut sy = page_top(m);
                sy += self.segmented_row(ctx, x, sy, cw, "Scroll direction", &[
                    ("Natural", m.scroll_direction == "natural", "scrolldir:natural", 110),
                    ("Traditional", m.scroll_direction == "traditional", "scrolldir:traditional", 110),
                ], m, t);
                // v0.0.241: wrap extra shifts rows below
                // (label fits one line at font20 / 480,
                // extra 0 there).
                let extra = self.switch_row(ctx, x, sy + m.settings_control_height + m.section_gap, "Smooth scrolling", m.smooth_scrolling, "scrollsmooth", m, t);
                sy += 2 * (m.settings_control_height + m.section_gap) + extra;
                self.log_fixed_switch(ctx, "scrolling",
                    m.settings_control_height + m.section_gap,
                    extra, m);
                sy += self.segmented_row(ctx, x, sy, cw, "Scroll bars", &[
                    ("Always", m.scrollbar_visibility == "always", "scrollbarvis:always", 90),
                    ("Automatic", m.scrollbar_visibility == "automatic", "scrollbarvis:automatic", 100),
                    ("When scrolling", m.scrollbar_visibility == "when-scrolling", "scrollbarvis:when-scrolling", 130),
                ], m, t);
                sy += m.settings_control_height + m.section_gap;
                sy += self.segmented_row(ctx, x, sy, cw, "Click in scroll bar", &[
                    ("Jump to page", m.scrollbar_click == "page", "scrollbarclick:page", 130),
                    ("Jump to position", m.scrollbar_click == "position", "scrollbarclick:position", 150),
                ], m, t);
                sy += m.settings_control_height + m.section_gap;
                self.row_label(ctx, x, sy, m, t, "Scroll speed");
                self.stepper_at(ctx, x + 200, sy,
                    &format!("{:.2}×", m.scroll_speed),
                    "scrollspeed:-", "scrollspeed:+", m, t);
                self.standalone_row(ctx, x, sy + m.settings_control_height + m.section_gap, cw, m, t, "Markpad pages follow the wheel, the page dots and drags. Settings scrolls in steps; smooth scrolling applies in apps that animate their own scrolling.");
            }
            "lockscreen" => {
                // Lock Screen (v0.0.9): the idle tokens live in
                // lock.toml. markhor-session's idle watcher reads them
                // live — lock_idle_minutes starts markhor-lock,
                // saver_idle_minutes starts markhor-saver (0 = never for
                // both) — and markhor-saver reads require_password when
                // input wakes it.
                let lv = markhor_core::read_toml_json(&markhor_core::config_file("lock.toml"));
                let lock_min = lv.get("lock_idle_minutes").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let saver_min = lv.get("saver_idle_minutes").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let req_pw = lv.get("require_password").and_then(|v| v.as_bool()).unwrap_or(true);
                let fmt_min = |v: f64| -> String {
                    if v <= 0.0 {
                        "Never".to_string()
                    } else if v.fract() == 0.0 {
                        format!("{} min", v as i64)
                    } else {
                        format!("{:.1} min", v)
                    }
                };
                // v0.0.160: stepper column yields for the
                // measured labels (238 at font_size 17).
                let loff = control_col_off(ctx, &["Lock after idle", "Screen saver after idle"], 200, m);
                // v0.0.241: sequential token pitch (was
                // fixed 64/108/152/196); the switch's
                // wrap extra shifts the note below
                // ("wake" painted over it at font20 /
                // 640 and 480).
                let pitch = m.form_row_height;
                let mut y = page_top(m);
                self.row_label_w(ctx, x, y, (loff - m.label_control_gap).max(0) as f64, m, t, "Lock after idle");
                self.stepper_at(ctx, x + loff, y, &fmt_min(lock_min),
                    "lockidle:-", "lockidle:+", m, t);
                y += pitch;
                self.row_label_w(ctx, x, y, (loff - m.label_control_gap).max(0) as f64, m, t, "Screen saver after idle");
                self.stepper_at(ctx, x + loff, y, &fmt_min(saver_min),
                    "saveridle:-", "saveridle:+", m, t);
                y += pitch;
                let extra = self.switch_row(ctx, x, y, "Require password to wake", req_pw, "lockreqpw", m, t);
                y += pitch + extra;
                self.log_fixed_switch(ctx, "lockscreen", pitch, extra, m);
                let lines = [
                    "The screen saver shows your wallpaper with the clock;".to_string(),
                    "  any key or pointer movement wakes it — to the lock".to_string(),
                    "  screen when a password is required, otherwise".to_string(),
                    "  straight back to your session.".to_string(),
                ];
                let ny = self.info_lines(ctx, x, y, &lines, m, t)
                    + m.spacing_sm;
                self.button(ctx, x, ny, 200, "Lock Now", false,
                    "host:lock-now", m, t);
            }
            "login-screen" => self.page_login_screen(ctx, x, cw, m, t),
            "battery" => self.page_battery(ctx, x, cw, m, t),
            "accessibility" => {
                // v0.0.154 (owner video review item 5): the
                // Accessibility page macOS has and Markhor
                // lacked. Reduce Motion / cursor size / text
                // size / colour mode are mirrors of the same
                // single-source tokens their home pages write
                // (motion-reduce, cursor-size:, font:, mode:
                // actions — one token, two doors). Reduce
                // Transparency / Increase Contrast /
                // Differentiate Without Colour are new
                // metrics tokens with real consumers
                // (markhor-theme apply_accessibility + effective
                // alphas; markhor-control checkmark).
                // v0.0.240: sequential reflow (token
                // form pitch + wrap extra); "Colour"
                // wrapped over the Colour mode row at
                // font_size 20 / 640.
                let pitch = m.form_row_height;
                let mut shift = 0;
                let mut extra = 0;
                let e = self.switch_row(ctx, x, page_top(m), "Reduce Motion", m.reduce_motion, "motion-reduce", m, t);
                extra += e; shift += pitch - 48 + e;
                let e = self.switch_row(ctx, x, 112 + shift, "Reduce Transparency", m.reduce_transparency, "a11y-transparency", m, t);
                extra += e; shift += pitch - 48 + e;
                let e = self.switch_row(ctx, x, 160 + shift, "Increase Contrast", m.increase_contrast, "a11y-contrast", m, t);
                extra += e; shift += pitch - 48 + e;
                let e = self.switch_row(ctx, x, 208 + shift, "Differentiate Without Colour", m.differentiate_without_colour, "a11y-differentiate", m, t);
                extra += e; shift += pitch - 48 + e;
                self.row_label(ctx, x, 256 + shift, m, t, "Colour mode");
                // v0.0.212: selection modal with a
                // mini-window preview (same mode:
                // write as Appearance, two doors).
                let colour_label = match t.mode.as_str() {
                    "dark" => "Dark — change",
                    "high-contrast" => "High Contrast — change",
                    _ => "Light — change",
                };
                let (ctw, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, colour_label);
                let cbw = ((ctw as i32) + 28).clamp(160, (cw - 200).max(160));
                self.button(ctx, x + 200, 256 + shift, cbw, colour_label, false, "modal:colour-mode", m, t);
                self.row_label(ctx, x, 304 + shift, m, t, "Cursor size");
                self.stepper_at(ctx, x + 200, 304 + shift,
                    &format!("{} px", t.cursor_size),
                    "cursor-size:-", "cursor-size:+", m, t);
                self.row_label(ctx, x, 352 + shift, m, t, "Text size");
                self.stepper_at(ctx, x + 200, 352 + shift,
                    &format!("{} pt", m.font_size as i32),
                    "font:-", "font:+", m, t);
                self.info_lines(ctx, x, 400 + shift, &[
                    "Reduce Transparency makes frosted panels opaque;".to_string(),
                    "  Increase Contrast strengthens secondary text and".to_string(),
                    "  borders; Differentiate Without Colour adds shape".to_string(),
                    "  cues (checkmarks) where state was colour-only.".to_string(),
                    "Zoom, sticky/slow keys and a screen reader have no".to_string(),
                    "  backend yet — named deferred, not faked.".to_string(),
                ], m, t);
                self.log_fixed_switch(ctx, "accessibility", pitch, extra, m);
            }
            "control-center" => {
                // v0.0.156 (item 6c): which Control Hub
                // modules show (control.toml show_<id>,
                // markhor-control reads it on every open).
                let cv = markhor_core::read_toml_json(&markhor_core::config_file("control.toml"));
                let getb = |k: &str| cv.get(k).and_then(|v| v.as_bool()).unwrap_or(true);
                let mut y = page_top(m);
                for (key, label) in [
                    ("show_wifi", "Wi-Fi"),
                    ("show_bluetooth", "Bluetooth"),
                    ("show_sound", "Sound"),
                    ("show_brightness", "Brightness"),
                    ("show_dark", "Dark Mode"),
                    ("show_focus", "Focus"),
                    ("show_stage", "Stage Manager"),
                    ("show_night", "Night Mode"),
                ] {
                    y += m.form_row_height + self.switch_row(ctx, x, y, label, getb(key),
                        &format!("ccmod:{}", key), m, t);
                }
                self.info_lines(ctx, x, y + 8, &[
                    "Hidden modules leave Control Hub at next".to_string(),
                    "  open. Reordering modules is not available yet".to_string(),
                    "  (named deferred).".to_string(),
                ], m, t);
            }
            "login-items" => {
                // v0.0.155 (item 6a): real XDG autostart
                // entries; the switch writes the user-dir
                // shadow copy (Hidden=) markhor-session honours
                // at next login.
                let entries = markhor_session::autostart_entries();
                if entries.is_empty() {
                    self.info_lines(ctx, x, page_top(m), &[
                        "No login items.".to_string(),
                        "Apps that install an autostart entry appear".to_string(),
                        "  here with their own switch.".to_string(),
                    ], m, t);
                } else {
                    let mut y = page_top(m);
                    for e in &entries {
                        // S14-216: session supervises the
                        // polkit agent itself and always
                        // filters these autostart entries —
                        // a switch here would be dead.
                        if (e.file.starts_with("polkit-")
                            && e.file.contains("authentication-agent"))
                            || e.file == "lxpolkit.desktop"
                            || e.file == "markhor-polkit-agent.desktop"
                        {
                            y = self.info_lines(ctx, x, y, &[
                                format!("{} — managed by Markhor \
                                         (authentication agent, \
                                         always on)", e.label),
                            ], m, t) + m.spacing_xs;
                            continue;
                        }
                        // v0.0.233: foreign agents / other-
                        // desktop entries are shown with
                        // their reason, never silently
                        // dropped and never launched.
                        let label = match &e.hidden_reason {
                            Some(why) => format!(
                                "{} — hidden ({})", e.label, why),
                            None => e.label.clone(),
                        };
                        y += m.form_row_height + self.switch_row(ctx, x, y, &label,
                            e.enabled && e.hidden_reason.is_none(),
                            &format!("loginitem:{}", e.file), m, t);
                    }
                    self.info_lines(ctx, x, y + 8, &[
                        "Changes apply at next login. A switched-off".to_string(),
                        "  item is shadowed in ~/.config/autostart with".to_string(),
                        "  Hidden=true; the system entry is untouched.".to_string(),
                    ], m, t);
                }
            }
            "default-apps" => {
                // v0.0.155 (item 6b): cycle buttons over
                // mimeapps.list; candidates are installed
                // apps declaring the category MimeType=.
                let home = std::path::PathBuf::from(
                    std::env::var("HOME").unwrap_or_default());
                let path = markhor_core::apps::mimeapps_path_in(&home);
                let mut y = page_top(m);
                let doff = control_col_off(ctx,
                    &["Web browser", "File manager", "Image viewer"],
                    200, m).min((cw - 200).max(140));
                for (cat, label, mimes) in DEFAULT_APP_CATEGORIES {
                    let user_id = markhor_core::apps::default_app_id_in(&path, mimes[0]);
                    let is_system = user_id.is_none();
                    let cur_id = user_id.or_else(|| system_default_app(mimes[0]));
                    let cands = default_app_candidates(mimes);
                    let cur_name = cur_id.as_deref()
                        .and_then(|id| cands.iter()
                            .find(|a| format!("{}.desktop", a.id) == id)
                            .map(|a| a.name.clone()))
                        .or_else(|| cur_id.as_deref().map(|id|
                            markhor_core::names::prettify_name(
                                id.trim_end_matches(".desktop"))))
                        .unwrap_or_else(|| "None set".to_string());
                    let cur_name = if is_system && cur_id.is_some() {
                        format!("{} (system)", cur_name)
                    } else { cur_name };
                    let btn = if cands.is_empty() {
                        format!("{} (no apps installed)", cur_name)
                    } else {
                        format!("{} — change", cur_name)
                    };
                    y += self.change_row(ctx, x, y, cw, label, &btn,
                        &format!("modal:defapp:{}", cat), doff, m, t);
                }
                self.info_lines(ctx, x, y + 8, &[
                    "Files Open With and xdg-open honour these choices.".to_string(),
                    "  Minder always opens folders itself, and a".to_string(),
                    "  BROWSER environment variable can override the".to_string(),
                    "  web browser in some programs.".to_string(),
                ], m, t);
            }
            "privacy" => {
                // v0.0.155: per-app notification switches
                // (same notify.toml disabled_apps the
                // Notifications page writes, markhor-notify reads
                // live) — the page is controls now, not only
                // info lines.
                let autostart = markhor_session::autostart_entries();
                let snap = self.snap_for("privacy");
                let (ssh, smb, geo) = snap.as_ref().map(|sn| (
                    sn.ssh_state.clone(), sn.smb_state.clone(),
                    sn.geoclue_present))
                    .unwrap_or_else(|| ("reading…".into(),
                        "reading…".into(), false));
                let lines = vec![
                    format!("Login items: {} (Login Items page)", autostart.len()),
                    format!("Remote login (SSH): {}", ssh),
                    format!("File sharing (SMB): {}", smb),
                    "  Sharing services are system services; Settings                      reports their real state and does not start them                      silently — manage them with systemctl.".to_string(),
                    if geo {
                        "Location services: GeoClue is present; Markhor                          itself does not read or store your location."
                            .to_string()
                    } else {
                        "Location services: no GeoClue on this machine;                          Markhor does not read or store your location."
                            .to_string()
                    },
                    "Analytics: none. Markhor sends no usage data anywhere."
                        .to_string(),
                    "Camera/microphone access is handled by applications"
                        .to_string(),
                    "  and the X server on this system; Markhor does not"
                        .to_string(),
                    "  grant or record device access.".to_string(),
                    "Notification history is stored locally at".to_string(),
                    "  ~/.local/share/markhor/notifications.json".to_string(),
                ];
                let mut y = page_top(m)
                    + self.confirm_row(ctx, x, page_top(m), cw, m, t);
                y = self.info_lines(ctx, x, y, &lines, m, t)
                    + m.spacing_sm;
                self.button(ctx, x, y, 260,
                    "Clear Notification History…", false,
                    "host:notif-history-clear", m, t);
                y += m.form_row_height + m.spacing_sm;
                self.row_label(ctx, x, y, m, t, "Notifications by app");
                y += m.form_row_height;
                let nv = markhor_core::read_toml_json(&markhor_core::config_file("notify.toml"));
                let disabled: Vec<String> = nv.get("disabled_apps")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
                    .unwrap_or_default();
                let seen = seen_notify_apps();
                if seen.is_empty() {
                    self.info_lines(ctx, x, y, &[
                        "No app has sent a notification yet.".to_string(),
                    ], m, t);
                } else {
                    for app in &seen {
                        let on = !disabled.iter().any(|d| d == app);
                        y += m.form_row_height + self.switch_row(ctx, x, y, app, on,
                            &format!("notif-app:{}", app), m, t);
                    }
                }
            }
            "users" => self.page_users(ctx, x, cw, m, t),
            "general" => {
                // v0.0.228 General hub (audit C C3): live
                // summary rows into the real pages.
                let info = self.about_info();
                let lang = markhor_core::read_toml_json(
                    &markhor_core::config_file("language.toml"))
                    .get("locale").and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| std::env::var("LANG")
                        .unwrap_or_default());
                // File reads only (S14-003): no
                // timedatectl subprocess in a painter.
                let tz = timezone_from_files(
                    &std::fs::read_to_string(
                        std::env::var("MARKHOR_TIMEZONE_FILE")
                            .unwrap_or_else(|_| "/etc/timezone".into()))
                        .unwrap_or_default(),
                    &std::fs::read_link("/etc/localtime")
                        .map(|p| p.to_string_lossy().to_string())
                        .unwrap_or_default());
                let lines = vec![
                    format!("{} — Markhor {} on {}",
                        info.device_name, markhor_core::version(), info.os),
                    format!("  User: {}", info.user),
                ];
                let mut y = self.info_lines(ctx, x, page_top(m),
                    &lines, m, t) + m.section_gap;
                let rows: Vec<(String, &str)> = vec![
                    (format!("About This Computer… — {} · {}",
                        info.chip, info.memory), "page:about"),
                    (format!("Software Update… — {}",
                        if self.update_status.is_empty() {
                            "check for updates".to_string()
                        } else {
                            self.update_status.clone()
                        }), "page:software-update"),
                    (format!("Storage… — {}", info.storage_line),
                        "page:storage"),
                    (format!("Language & Region… — {}",
                        markhor_core::names::locale_friendly(&lang)),
                        "page:language"),
                    (format!("Date & Time… — {}",
                        markhor_core::names::timezone_friendly(&tz)),
                        "page:date-time"),
                    (format!("Login Items… — {} item(s)",
                        markhor_session::autostart_entries().len()),
                        "page:login-items"),
                    (format!("Appearance… — {} · {}",
                        match t.mode.as_str() {
                            "dark" => "Dark",
                            "high-contrast" => "High Contrast",
                            _ => "Light",
                        },
                        markhor_theme::wallpaper::Store::load().effective_default(t).label()),
                        "page:appearance"),
                ];
                for (label, action) in &rows {
                    // Detail yields before the row name ever
                    // truncates at large text.
                    let need = markhor_render::text_size(ctx,
                        &m.font_family, m.font_size,
                        markhor_render::Weight::Normal, label)
                        .0.ceil() as i32 + 2 * m.spacing_sm;
                    let shown = if need <= cw { label.clone() } else {
                        label.split(" — ").next()
                            .unwrap_or(label).to_string()
                    };
                    self.button(ctx, x, y, cw.max(200), &shown, false,
                        action, m, t);
                    if shown != *label {
                        y += m.form_row_height;
                        y = self.info_lines(ctx, x, y, &[
                            format!("  {}", label.splitn(2, " — ")
                                .nth(1).unwrap_or("")),
                        ], m, t) + m.spacing_xs;
                    } else {
                        y += m.form_row_height;
                    }
                }
                let snap = self.snap_for("general");
                let (ssh, smb) = snap.as_ref().map(|sn| (
                    sn.ssh_state.clone(), sn.smb_state.clone()))
                    .unwrap_or_else(|| ("reading…".into(),
                        "reading…".into()));
                y += m.spacing_sm;
                y = self.info_lines(ctx, x, y, &[
                    format!("Sharing — Remote login (SSH): {} ·                              File sharing (SMB): {}", ssh, smb),
                ], m, t) + m.spacing_sm;
                for (label, action) in [
                    ("Users…", "page:users"),
                    ("Network…", "page:network"),
                    ("Printers & Scanners…", "page:printers"),
                    ("Privacy & Security…", "page:privacy"),
                ] {
                    self.button(ctx, x, y, cw.max(200), label, false,
                        action, m, t);
                    y += m.form_row_height;
                }
                self.content_bottom = self.content_bottom.max(y);
            }
            "wallpaper" => {
                self.page_wallpaper(ctx, x, cw, m, t);
            }
            "screen-saver" => {
                let lv = markhor_core::read_toml_json(&markhor_core::config_file("lock.toml"));
                let saver_min = lv.get("saver_idle_minutes").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let req_pw = lv.get("require_password").and_then(|v| v.as_bool()).unwrap_or(true);
                // v0.0.160: stepper column yields for the
                // measured label (293 at font_size 17).
                let soff = control_col_off(ctx, &["Start screen saver after idle"], 300, m);
                // v0.0.241: sequential token pitch (was
                // fixed 64/108/152); switch wrap extra
                // shifts the note below, as Lock Screen.
                let pitch = m.form_row_height;
                let mut y = page_top(m);
                self.row_label_w(ctx, x, y, (soff - m.label_control_gap).max(0) as f64, m, t, "Start screen saver after idle");
                self.stepper_at(ctx, x + soff, y,
                    &if saver_min <= 0.0 { "Never".to_string() }
                     else { format!("{} min", saver_min as i64) },
                    "saveridle:-", "saveridle:+", m, t);
                y += pitch;
                let extra = self.switch_row(ctx, x, y, "Require password to wake", req_pw, "lockreqpw", m, t);
                y += pitch + extra;
                let style = lv.get("saver_style").and_then(|v| v.as_str()).unwrap_or("wallpaper");
                let extra2 = self.segmented_row(ctx, x, y, cw, "Style", &[
                    ("Wallpaper", style != "clock", "saverstyle:wallpaper", 110),
                    ("Clock", style == "clock", "saverstyle:clock", 110),
                ], m, t);
                y += pitch + extra2;
                self.log_fixed_switch(ctx, "screen-saver", pitch, extra, m);
                let ny = self.info_lines(ctx, x, y, &["The saver shows your wallpaper with the clock (markhor-saver);".to_string(), "  markhor-session's idle watcher reads saver_idle_minutes live.".to_string()], m, t) + m.spacing_sm;
                self.button(ctx, x, ny, 200, "Preview", false,
                    "host:saver-preview", m, t);
                self.button(ctx, x + 200 + m.spacing_sm, ny, 200,
                    "Lock Screen…", false, "page:lockscreen", m, t);
            }
            "focus" => {
                // v0.0.232: Focus schedule (markhor-notify reads
                // focus_schedule_* in notify.toml live).
                let nv = markhor_core::read_toml_json(&markhor_core::config_file("notify.toml"));
                let dnd = nv.get("dnd").and_then(|v| v.as_bool()).unwrap_or(false);
                let sched = nv.get("focus_schedule_enabled")
                    .and_then(|v| v.as_bool()).unwrap_or(false);
                let start = nv.get("focus_start_minutes")
                    .and_then(|v| v.as_i64()).unwrap_or(22 * 60);
                let end = nv.get("focus_end_minutes")
                    .and_then(|v| v.as_i64()).unwrap_or(7 * 60);
                let mut y = page_top(m);
                y += m.form_row_height + self.switch_row(ctx, x, y, "Do Not Disturb", dnd,
                    "notif-dnd", m, t);
                y += m.form_row_height + self.switch_row(ctx, x, y, "Focus schedule", sched,
                    "focus-schedule", m, t);
                for (label, mins, act) in [
                    ("Schedule starts", start, "focus-start"),
                    ("Schedule ends", end, "focus-end"),
                ] {
                    self.row_label(ctx, x, y, m, t, label);
                    let foff = control_col_off(ctx,
                        &["Schedule starts", "Schedule ends"], 260, m);
                    self.stepper_at(ctx, x + foff, y,
                        &format!("{:02}:{:02}", mins / 60, mins % 60),
                        &format!("{}:-", act), &format!("{}:+", act), m, t);
                    y += m.form_row_height;
                }
                let active_now = markhor_core::local_minutes()
                    .map(|now| markhor_core::focus_schedule_active(
                        sched, start, end, now)).unwrap_or(false);
                y = self.info_lines(ctx, x, y, &[
                    format!("Schedule is {} now. Focus silences                              notification banners (markhor-notify reads                              notify.toml live); a window that crosses                              midnight wraps.",
                        if active_now { "active" } else { "not active" }),
                ], m, t) + m.spacing_sm;
                self.button(ctx, x, y, 220, "Notifications…", false,
                    "page:notifications", m, t);
            }
            "printers" => self.page_printers(ctx, x, cw, m, t),
            "date-time" => self.page_datetime(ctx, x, cw, m, t),
            "language" => self.page_language(ctx, x, cw, m, t),
            "software-update" => {
                // S14-249/251: sequential y (was buttons at
                // a fixed 132 over wrapped text), measured
                // buttons that stack, and the real package
                // list, scrollable with the page.
                let mut y = self.info_lines(ctx, x, page_top(m), &[
                    if self.update_status.is_empty() {
                        "Check for package updates. The check \
                         refreshes apt's lists first (no password \
                         needed); installing happens in the \
                         Markhor Store's Updates tab.".to_string()
                    } else { self.update_status.clone() },
                ], m, t) + m.section_gap;
                let meas = |text: &str| markhor_render::text_size(ctx,
                    &m.font_family, m.font_size,
                    markhor_render::Weight::Normal, text).0.ceil() as i32
                    + 2 * m.spacing_lg;
                let bw1 = meas("Check for Updates");
                let bw2 = meas("Open Markhor Store");
                self.button(ctx, x, y, bw1.min(cw), "Check for Updates",
                    true, "update:check", m, t);
                if bw1 + m.spacing_sm + bw2 <= cw {
                    self.button(ctx, x + bw1 + m.spacing_sm, y, bw2,
                        "Open Markhor Store", false, "update:store", m, t);
                    y += m.form_row_height;
                } else {
                    y += m.form_row_height;
                    self.button(ctx, x, y, bw2.min(cw),
                        "Open Markhor Store", false, "update:store", m, t);
                    y += m.form_row_height;
                }
                if self.update_checked && !self.update_packages.is_empty() {
                    let mut lines = vec![format!(
                        "Available updates ({}):",
                        self.update_packages.len())];
                    lines.extend(self.update_packages.iter()
                        .map(|p| format!("  {}", p)));
                    y = self.info_lines(ctx, x, y + m.spacing_sm,
                        &lines, m, t);
                }
                self.content_bottom = self.content_bottom.max(y);
            }
            "storage" => self.page_storage(ctx, x, cw, m, t),
            _ => {
                markhor_render::draw_text_box(ctx, x as f64, page_top(m) as f64, cw as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "Nothing here yet.", false);
            }
        }
    }

    // ---- v0.0.214 host-system pages ----
    // Real host controls (owner: most Settings was
    // read-only). Balanced padding: every row uses
    // the form_row_height pitch (v0.0.227: was
    // pitch-spacing_xs/md 44/36 on list rows, 76 on
    // Displays scaling, 48+spacing_md on Users —
    // same rows, different pitches by page; label-
    // only rows advance sidebar_row_height, sections
    // end with section_gap) and spacing tokens;
    // lists come from TTL caches so band repaints do
    // not respawn nmcli/bluetoothctl/lsblk/du.

    fn host_log(&self, line: String) {
        println!("{}", line);
        use std::io::Write;
        let _ = std::io::stdout().flush();
        markhor_core::log("markhor-settings", &line);
    }

    fn host_field(&mut self, ctx: &cairo::Context, x: i32, y: i32, w: i32,
                  field: &'static str, placeholder: &str, masked: bool,
                  m: &markhor_theme::Metrics, t: &Theme) {
        let (text, cursor) = match field {
            "wifi-pw" => (self.wifi_pw.clone(), self.wifi_pw_c),
            "new-user" => (self.new_user.clone(), self.new_user_c),
            "disk-label" => (self.disk_label.clone(), self.disk_label_c),
            "luks-pw" => (self.luks_pw.clone(), self.luks_pw_c),
            "full-name" => (self.full_name.clone(), self.full_name_c),
            "hotspot-ssid" => (self.hotspot_ssid.clone(), self.hotspot_ssid_c),
            "hotspot-pw" => (self.hotspot_pw.clone(), self.hotspot_pw_c),
            "proxy-host" => (self.proxy_host.clone(), self.proxy_host_c),
            "proxy-port" => (self.proxy_port.clone(), self.proxy_port_c),
            "printer-name" => (self.printer_name.clone(), self.printer_name_c),
            "printer-uri" => (self.printer_uri.clone(), self.printer_uri_c),
            "login-greeting" => (self.login_greeting.clone(), self.login_greeting_c),
            _ => (self.manual_time.clone(), self.manual_time_c),
        };
        let focused = self.host_focus == Some(field);
        let ch = m.settings_control_height;
        markhor_render::fill_rounded(ctx, x as f64, y as f64, w as f64, ch as f64,
            m.control_radius, t.colors.c(&t.colors.background));
        let stroke = if focused { t.colors.c(&t.colors.accent) }
            else { t.colors.c(&t.colors.border) };
        markhor_render::stroke_rounded(ctx, x as f64, y as f64, w as f64, ch as f64,
            m.control_radius, stroke, if focused { 2.0 } else { 1.0 });
        let shown = if text.is_empty() { placeholder.to_string() }
            else if masked { "•".repeat(text.chars().count()) }
            else { text.clone() };
        let col = if text.is_empty() { t.colors.c(&t.colors.text_secondary) }
            else { t.colors.c(&t.colors.text) };
        markhor_render::draw_text_box_vcenter(ctx, (x + m.spacing_sm) as f64, y as f64,
            (w - 2 * m.spacing_sm).max(0) as f64, ch as f64, &m.font_family,
            m.font_size, markhor_render::Weight::Normal, col, &shown, false);
        if focused {
            let upto = if masked { "•".repeat(text[..cursor.min(text.len())].chars().count()) }
                else { text[..cursor.min(text.len())].to_string() };
            let (tw, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size,
                markhor_render::Weight::Normal, &upto);
            markhor_render::set(ctx, t.colors.c(&t.colors.accent));
            ctx.rectangle(x as f64 + m.spacing_sm as f64 + tw, y as f64 + (ch as f64 - 16.0) / 2.0, 1.5, 16.0);
            let _ = ctx.fill();
        }
        self.hits.push(Hit { x, y, w, h: ch, action: format!("host-field:{}", field) });
    }

    /// Pending destructive confirm as a proper sheet
    /// card at the top of the page (D S13-046: was a
    /// bare inline row): wrapped question, measured
    /// Cancel/Confirm buttons, Cancel focused when it
    /// appears (see draw). Returns height consumed.
    fn confirm_row(&mut self, ctx: &cairo::Context, x: i32, y: i32, cw: i32,
                   m: &markhor_theme::Metrics, t: &Theme) -> i32 {
        if self.confirm_action.is_none() { return 0; }
        let label = format!("Confirm: {}?", self.confirm_label);
        let pad = m.card_padding.max(8);
        let inner = (cw - 2 * pad).max(80);
        let (_, extra) = self.wrap_extra(ctx, inner, m.font_size, m, &label);
        let text_h = m.settings_control_height + extra;
        let card_h = pad + text_h + m.spacing_sm
            + m.settings_control_height + pad;
        markhor_render::fill_rounded(ctx, x as f64, y as f64,
            cw as f64, card_h as f64, m.card_radius,
            t.colors.c(&t.colors.background));
        markhor_render::stroke_rounded(ctx, x as f64, y as f64,
            cw as f64, card_h as f64, m.card_radius,
            t.colors.c(&t.colors.accent), 1.5);
        self.standalone_row(ctx, x + pad, y + pad, inner, m, t, &label);
        let by = y + pad + text_h + m.spacing_sm;
        let meas = |text: &str| markhor_render::text_size(ctx,
            &m.font_family, m.font_size,
            markhor_render::Weight::Normal, text).0.ceil() as i32
            + 2 * m.spacing_lg;
        let cancel_w = meas("Cancel").max(110);
        let confirm_w = meas("Confirm").max(130);
        // macOS order: Cancel first, destructive last.
        self.button(ctx, x + pad, by, cancel_w, "Cancel", false,
            "host:confirm-cancel", m, t);
        self.button(ctx, x + pad + cancel_w + m.spacing_sm, by,
            confirm_w, "Confirm", true, "host:confirm", m, t);
        card_h + m.section_gap
    }

    /// v0.0.231: request a HostSnap refresh for a
    /// deepened page (worker thread; painters read
    /// the installed snap only). No-op while a
    /// collection for the same page is in flight, or
    /// when the installed snap is still fresh and
    /// `force` is false.
    fn snap_request(&mut self, page: &str, force: bool) {
        if !host_snap_page(page) {
            return;
        }
        if self.snap_loading.as_deref() == Some(page) {
            return;
        }
        if !force {
            if let Some(s) = &self.host_snap {
                if s.page == page {
                    if let Some(at) = s.at {
                        let ttl = if page == "storage" { 30 } else { 15 };
                        if at.elapsed().as_secs() < ttl {
                            return;
                        }
                    }
                }
            }
        }
        self.snap_loading = Some(page.to_string());
        let tx = self.snap_tx.clone();
        let page = page.to_string();
        std::thread::spawn(move || {
            if page == "storage" {
                let mut fast = HostSnap {
                    page: "storage".into(),
                    at: Some(std::time::Instant::now()),
                    storage_measuring: true,
                    ..Default::default()
                };
                collect_storage_disks(&mut fast);
                let _ = tx.send(fast);
            }
            let snap = collect_host_snap(&page);
            let _ = tx.send(snap);
        });
    }

    /// The installed snap for `page`, requesting a
    /// refresh when missing/stale. Painters call this
    /// and render a reading row while it loads.
    fn snap_for(&mut self, page: &str) -> Option<HostSnap> {
        self.snap_request(page, false);
        match &self.host_snap {
            Some(s) if s.page == page => Some(s.clone()),
            _ => None,
        }
    }

    /// v0.0.231 async dispatch: run `job` on a worker
    /// thread; completion lands in host_tick. One
    /// job at a time — a second click while busy is
    /// answered honestly, never queued silently.
    /// Returns true when the job was started.
    fn host_async<F>(&mut self, action: &str, what: &str,
                     refresh: Option<&'static str>,
                     disp: Option<DispConfirm>, job: F) -> bool
    where
        F: FnOnce() -> Result<String, String> + Send + 'static,
    {
        if let Some(busy) = &self.host_busy {
            self.status = format!(
                "Still working on {} — wait for it to finish", busy);
            return false;
        }
        self.host_busy = Some(what.to_string());
        self.status = format!("{}…", what);
        self.status_detail.clear();
        let tx = self.job_tx.clone();
        let (action, what) = (action.to_string(), what.to_string());
        std::thread::spawn(move || {
            let result = job();
            let _ = tx.send(HostJobResult {
                action, what, result, refresh,
                silent: false, clear_wifi_pw: false, disp,
            });
        });
        true
    }

    /// Poll snap + job channels (called from
    /// host_tick every loop iteration).
    fn host_poll(&mut self) {
        while let Ok(snap) = self.snap_rx.try_recv() {
            let page = snap.page.clone();
            if !snap.storage_measuring
                && self.snap_loading.as_deref() == Some(page.as_str()) {
                self.snap_loading = None;
            }
            self.host_log(format!(
                "SETTINGS_HOST_SNAP page={} disks={} bt={} sinks={} sources={} outputs={} conns={} users={} printers={} jobs={} scanners={}",
                page, snap.disks.len(), snap.bt_devs.len(),
                snap.sinks.len(), snap.sources.len(),
                snap.outputs.len(), snap.conns.len(),
                snap.users.len(), snap.printers.len(),
                snap.print_jobs.len(), snap.scanners.len()));
            if self.status.is_empty() {
                self.status = "Showing current system state \
                    — it refreshes automatically".into();
            }
            self.host_snap = Some(snap);
            self.host_epoch = self.host_epoch.wrapping_add(1);
            self.draw();
        }
        while let Ok(done) = self.job_rx.try_recv() {
            if !done.silent {
                self.host_busy = None;
            }
            if done.clear_wifi_pw {
                self.wifi_pw.clear();
                self.wifi_pw_c = 0;
            }
            if let Some(disp) = done.disp.clone() {
                if done.result.is_ok() {
                    self.disp_confirm = Some(disp);
                    self.disp_confirm_secs = 15;
                }
            }
            let ok = done.result.is_ok();
            if done.action == "update:check" {
                match done.result {
                    Ok(joined) => {
                        self.update_packages = if joined.is_empty() {
                            Vec::new()
                        } else {
                            joined.lines().map(|l| l.to_string())
                                .collect()
                        };
                        self.update_checked = true;
                        self.update_status = if self.update_packages.is_empty() {
                            "Up to date — apt refreshed its lists \
                             and reports no upgradable packages.".into()
                        } else {
                            format!("{} package update(s) available.",
                                self.update_packages.len())
                        };
                        self.status = self.update_status.clone();
                        println!("SETTINGS_UPDATE_CHECK count={}",
                            self.update_packages.len());
                    }
                    Err(e) => {
                        // Never "up to date" on error (S14-255).
                        self.update_packages.clear();
                        self.update_checked = false;
                        self.update_status = format!(
                            "Update check failed — {}", e);
                        self.status = "Update check failed — \
                            see Software Update".into();
                        self.status_detail = e;
                        println!("SETTINGS_UPDATE_CHECK error=1");
                    }
                }
            } else if done.silent {
                if let Err(e) = &done.result {
                    self.status = markhor_core::names::error_friendly(
                        &done.what, e);
                    self.status_detail = e.clone();
                }
            } else {
                self.host_result(&done.what, done.result);
            }
            self.host_log(format!(
                "SETTINGS_ACTION_COMPLETE action={} ok={} status={:?}",
                done.action, ok, self.status));
            // Invalidate TTL caches the old synchronous
            // path cleared inline.
            self.wifi_cache = None;
            self.bt_cache = None;
            self.disks_cache = None;
            self.home_usage_cache = None;
            if let Some(page) = done.refresh {
                self.snap_request(page, true);
            }
            self.host_epoch = self.host_epoch.wrapping_add(1);
            self.theme.poll();
            self.draw();
        }
    }

    fn wifi_list_cached(&mut self) -> Vec<markhor_core::WifiNetwork> {
        let fresh = self.wifi_cache.as_ref()
            .map(|(at, _)| at.elapsed().as_secs() < 8).unwrap_or(false);
        if !fresh {
            self.wifi_cache = Some((std::time::Instant::now(), markhor_core::wifi_list()));
        }
        self.wifi_cache.as_ref().map(|(_, v)| v.clone()).unwrap_or_default()
    }

    fn bt_list_cached(&mut self) -> Vec<markhor_core::BtDevice> {
        let fresh = self.bt_cache.as_ref()
            .map(|(at, _)| at.elapsed().as_secs() < 8).unwrap_or(false);
        if !fresh {
            self.bt_cache = Some((std::time::Instant::now(), markhor_core::bt_devices()));
        }
        self.bt_cache.as_ref().map(|(_, v)| v.clone()).unwrap_or_default()
    }

    fn disks_cached(&mut self) -> Vec<DiskRow> {
        let fresh = self.disks_cache.as_ref()
            .map(|(at, _)| at.elapsed().as_secs() < 8).unwrap_or(false);
        if !fresh {
            let mut rows = fresh_disks().unwrap_or_default();
            rows.retain(|d| d.typ != "loop");
            self.disks_cache = Some((std::time::Instant::now(), rows));
        }
        self.disks_cache.as_ref().map(|(_, v)| v.clone()).unwrap_or_default()
    }

    /// Label + "X — change" button row; stacks the
    /// button full-width below the label when the
    /// friendly name does not fit beside it (font17).
    /// Returns y advance.
    /// v0.0.242: Appearance "… — change" row (Mode /
    /// Font / Icon theme). The hand-rolled buttons were
    /// clamped to the label-column remainder, so at
    /// 640 px / font20 even "Light — change" and
    /// "Inter — change" ellipsised, and a long
    /// installed icon theme name truncated to
    /// "WhiteSur Da…". Same stacking pattern as
    /// change_row / the v0.0.236 Wallpaper row: when
    /// the measured need exceeds the column remainder
    /// the button stacks under its label at full
    /// content width; if even that cannot fit the
    /// " — change" suffix, the suffix drops so the
    /// value itself is never ellipsised. Inline layout
    /// (160 min) is unchanged when it fits. Returns
    /// the row advance.
    fn appearance_change_row(&mut self, ctx: &cairo::Context,
                             x: i32, y: i32, cw: i32, loff: i32,
                             row: &str, label: &str,
                             btn_label: &str, action: &str,
                             m: &markhor_theme::Metrics,
                             t: &Theme) -> i32 {
        let measure = |text: &str| markhor_render::text_size(
            ctx, &m.font_family, m.font_size,
            markhor_render::Weight::Normal, text).0 as i32 + 28;
        let orig_need = measure(btn_label);
        let avail = (cw - loff).max(0);
        let (btn_w, stacked, need, text) = if orig_need <= avail {
            (orig_need.clamp(160.min(avail), avail), 0,
             orig_need, btn_label.to_string())
        } else if orig_need <= cw {
            (orig_need.max(160).min(cw.max(0)), 1,
             orig_need, btn_label.to_string())
        } else {
            let short = btn_label.strip_suffix(" \u{2014} change")
                .unwrap_or(btn_label);
            let n = measure(short);
            (n.max(160).min(cw.max(0)), 1, n, short.to_string())
        };
        let log = format!(
            "SETTINGS_CHANGE_ROW row={} w={} cw={} avail={} orig_need={} need={} btn_w={} stacked={}",
            row, self.w, cw, avail, orig_need, need, btn_w,
            stacked);
        if !self.lines_log.contains(&log) {
            println!("{}", log);
            self.lines_log.push(log);
        }
        self.row_label(ctx, x, y, m, t, label);
        if stacked == 0 {
            self.button(ctx, x + loff, y, btn_w, &text,
                        false, action, m, t);
            m.form_row_height
        } else {
            self.button(ctx, x, y + m.sidebar_row_height,
                        btn_w, &text, false, action, m, t);
            m.sidebar_row_height + m.form_row_height
        }
    }

    /// v0.0.243: generalised v0.0.242 pattern for every
    /// change_row caller (Time zone, Sound devices,
    /// Language, printer, proxy, Caps Lock...). The row
    /// already stacked full-width, but kept the
    /// " — change" suffix clamped to cw, so e.g. Date
    /// & Time "UTC (no daylight saving) — ..." still
    /// ellipsised at font20/480. Inline layout is
    /// unchanged when the measured need fits beside
    /// the label; stacked, the suffix drops before the
    /// value itself ever ellipsises.
    fn change_row(&mut self, ctx: &cairo::Context, x: i32, y: i32,
                  cw: i32, row_label: &str, btn_label: &str,
                  action: &str, col_off: i32,
                  m: &markhor_theme::Metrics, t: &Theme) -> i32 {
        let measure = |text: &str| markhor_render::text_size(
            ctx, &m.font_family, m.font_size,
            markhor_render::Weight::Normal, text).0 as i32 + 28;
        let orig_need = measure(btn_label);
        let avail = (cw - col_off).max(0);
        let (btn_w, stacked, need, text) = if orig_need <= avail {
            (orig_need, 0, orig_need, btn_label.to_string())
        } else if orig_need <= cw {
            (orig_need, 1, orig_need, btn_label.to_string())
        } else {
            let short = btn_label.strip_suffix(" \u{2014} change")
                .unwrap_or(btn_label);
            let n = measure(short);
            (n.min(cw.max(0)), 1, n, short.to_string())
        };
        let row: String = row_label.to_lowercase().chars()
            .map(|c| if c.is_alphanumeric() { c } else { '-' })
            .collect();
        let log = format!(
            "SETTINGS_CHANGE_ROW row={} w={} cw={} avail={} orig_need={} need={} btn_w={} stacked={}",
            row.trim_matches('-'), self.w, cw, avail,
            orig_need, need, btn_w, stacked);
        if !self.lines_log.contains(&log) {
            println!("{}", log);
            self.lines_log.push(log);
        }
        if stacked == 0 {
            self.row_label_w(ctx, x, y,
                (col_off - m.label_control_gap).max(0) as f64,
                m, t, row_label);
            self.button(ctx, x + col_off, y, btn_w, &text, false,
                action, m, t);
            m.form_row_height
        } else {
            self.row_label(ctx, x, y, m, t, row_label);
            self.button(ctx, x, y + m.sidebar_row_height,
                btn_w, &text, false, action, m, t);
            m.sidebar_row_height + m.form_row_height
        }
    }

    fn page_mouse(&mut self, ctx: &cairo::Context, x: i32, cw: i32,
                  m: &markhor_theme::Metrics, t: &Theme) {
        // v0.0.232 depth: speed/double-click sliders,
        // natural scrolling, tapping, accel speed +
        // profile (xinput/libinput), double-click test.
        let pitch = m.form_row_height;
        let mut y = page_top(m);
        let snap = self.snap_for("mouse");
        self.te_slider(ctx, x, y, cw, "Pointer speed",
            m.pointer_speed * 100.0, 50.0, 200.0,
            &format!("{:.2}×", m.pointer_speed),
            "hslider:pointer-speed", m, t);
        y += pitch;
        self.te_slider(ctx, x, y, cw, "Double-click interval",
            m.double_click_ms as f64, 200.0, 900.0,
            &format!("{} ms", m.double_click_ms),
            "hslider:dblclick", m, t);
        y += pitch;
        let moff = control_col_off(ctx,
            &["Window resize grab (px)", "Cursor theme"], 240, m);
        self.row_label_w(ctx, x, y,
            (moff - m.label_control_gap).max(0) as f64, m, t,
            "Window resize grab (px)");
        self.stepper_at(ctx, x + moff, y,
            &m.resize_border.to_string(),
            "resizegrab:-", "resizegrab:+", m, t);
        y += pitch;
        y = self.info_lines(ctx, x, y, &[
            "Pointer speed applies via xset; double-click interval is \
             read live by the window manager and Files.".into(),
        ], m, t) + m.spacing_sm;
        // Cursor theme + size.
        self.row_label_w(ctx, x, y,
            (moff - m.label_control_gap).max(0) as f64, m, t,
            "Cursor theme");
        let cursor_label = format!("{} — change",
            markhor_core::names::theme_friendly(&t.cursor_theme));
        let (ctw, _) = markhor_render::text_size(ctx, &m.font_family,
            m.font_size, markhor_render::Weight::Normal, &cursor_label);
        let cbw = ((ctw as i32) + 28).clamp(160, (cw - moff).max(160));
        self.button(ctx, x + moff, y, cbw, &cursor_label, false,
            "modal:cursor-theme", m, t);
        y += pitch;
        self.row_label_w(ctx, x, y,
            (moff - m.label_control_gap).max(0) as f64, m, t,
            "Cursor size");
        self.stepper_at(ctx, x + moff, y,
            &format!("{} px", t.cursor_size),
            "cursor-size:-", "cursor-size:+", m, t);
        y += pitch + m.spacing_sm;
        // libinput controls from the snap.
        let xinput = snap.as_ref().map(|s| s.xinput_present)
            .unwrap_or(false);
        if xinput {
            match snap.as_ref().and_then(|s| s.natural_scrolling) {
                Some(on) => {
                    self.switch_row(ctx, x, y, "Natural scrolling", on,
                        "host:natural-scroll", m, t);
                    y += pitch;
                }
                None => {
                    y = self.info_lines(ctx, x, y, &[
                        "Natural scrolling: no pointer reported the \
                         libinput property.".into(),
                    ], m, t) + m.spacing_sm;
                }
            }
            match snap.as_ref().and_then(|s| s.tapping) {
                Some(on) => {
                    self.switch_row(ctx, x, y, "Tap to click", on,
                        "host:tapping", m, t);
                    y += pitch;
                }
                None => {
                    y = self.info_lines(ctx, x, y, &[
                        "Tap to click: no trackpad reported — a \
                         mouse has no tapping to set.".into(),
                    ], m, t) + m.spacing_sm;
                }
            }
            if let Some(sp) = snap.as_ref().and_then(|s| s.accel_speed) {
                self.te_slider(ctx, x, y, cw, "Acceleration speed",
                    sp * 100.0, -100.0, 100.0,
                    &format!("{:.2}", sp), "hslider:accel-speed", m, t);
                y += pitch;
            }
            if snap.as_ref().map(|s| s.accel_profile_present)
                .unwrap_or(false)
            {
                self.row_label(ctx, x, y, m, t, "Acceleration profile");
                // Device state, not a guessed default.
                let accel_cur = snap.as_ref()
                    .map(|s| s.accel_profile.clone())
                    .filter(|v| !v.is_empty())
                    .unwrap_or_else(|| "adaptive".into());
                let accel_label = format!("{} — change",
                    if accel_cur == "flat" { "Flat" } else { "Adaptive" });
                self.button(ctx, x + moff, y, 190, &accel_label, false,
                    "modal:accel-profile", m, t);
                y += pitch;
            } else {
                y = self.info_lines(ctx, x, y, &[
                    "Acceleration profile: no pointer reported \
                     the libinput property.".into(),
                ], m, t) + m.spacing_sm;
            }
            // Batch 9: real libinput trackpad methods/toggles.
            // Rows appear only when a device reports the
            // property; absence is stated, never faked.
            match snap.as_ref().and_then(|s| s.click_method.clone()) {
                Some(cur) => {
                    y += pitch + self.segmented_row(ctx, x, y, cw,
                        "Click method", &[
                            ("Button areas", cur == "button-areas",
                             "host:trackpad-choice:click_method:button-areas", 120),
                            ("Clickfinger", cur == "clickfinger",
                             "host:trackpad-choice:click_method:clickfinger", 110),
                        ], m, t);
                }
                None => {
                    y = self.info_lines(ctx, x, y, &[
                        "Click method: no trackpad reported the \
                         libinput property.".into(),
                    ], m, t) + m.spacing_sm;
                }
            }
            match snap.as_ref().and_then(|s| s.scroll_method.clone()) {
                Some(cur) => {
                    y += pitch + self.segmented_row(ctx, x, y, cw,
                        "Scroll method", &[
                            ("Two-finger", cur == "two-finger",
                             "host:trackpad-choice:scroll_method:two-finger", 110),
                            ("Edge", cur == "edge",
                             "host:trackpad-choice:scroll_method:edge", 76),
                            ("Button", cur == "button",
                             "host:trackpad-choice:scroll_method:button", 84),
                        ], m, t);
                }
                None => {
                    y = self.info_lines(ctx, x, y, &[
                        "Scroll method: no trackpad reported the \
                         libinput property.".into(),
                    ], m, t) + m.spacing_sm;
                }
            }
            for (key, label, _) in markhor_core::trackpad::TOGGLES {
                if let Some(on) = snap.as_ref()
                    .and_then(|s| s.trackpad_toggles.get(*key).copied())
                {
                    self.switch_row(ctx, x, y, label, on,
                        &format!("host:trackpad-toggle:{}", key), m, t);
                    y += pitch;
                }
            }
            y = self.info_lines(ctx, x, y, &[
                "Three/four-finger swipes and pinch are not delivered \
                 to X11 by libinput, so Markhor does not offer them. \
                 Keyboard equivalents: Ctrl+Up Mission Deck, \
                 Ctrl+Down App Exposé, Ctrl+Left/Right Places, \
                 Super+D Show Desktop (rebindable in Keyboard).".into(),
            ], m, t) + m.spacing_sm;
            y = self.info_lines(ctx, x, y, &[
                "  Scrolling, tapping and acceleration apply now and are \
                 saved for login.".into(),
            ], m, t) + m.spacing_sm;
        } else {
            y = self.info_lines(ctx, x, y, &[
                "Natural scrolling, tap-to-click and acceleration: \
                 xinput not installed — libinput settings cannot be \
                 read or changed here.".into(),
            ], m, t) + m.spacing_sm;
        }
        // Pointer + double-click test area.
        self.row_label(ctx, x, y, m, t,
            "Pointer test — move inside the box");
        y += m.sidebar_row_height;
        let test = (x, y, cw.max(160), 110);
        self.mouse_test = Some(test);
        markhor_render::fill_rounded(ctx, test.0 as f64, test.1 as f64,
            test.2 as f64, test.3 as f64, m.radius_sm,
            t.colors.c(&t.colors.surface));
        markhor_render::stroke_rounded(ctx, test.0 as f64, test.1 as f64,
            test.2 as f64, test.3 as f64, m.radius_sm,
            t.colors.c(&t.colors.border), 1.0);
        if let Some((px, py2)) = self.mouse_pos {
            ctx.arc(px as f64, py2 as f64, 7.0, 0.0,
                std::f64::consts::TAU);
            markhor_render::set(ctx, t.colors.c(&t.colors.accent));
            let _ = ctx.fill();
        }
        y += test.3 + m.spacing_sm;
        y = self.info_lines(ctx, x, y, &[format!(
            "Pointer speed now: {:.0} px/s (xset speed {:.2}×).",
            self.mouse_speed, m.pointer_speed)], m, t)
            + m.spacing_sm;
        self.button(ctx, x, y, 240, "Double-click here to test",
            false, "host:dbl-test", m, t);
        y += pitch;
        if !self.dbl_result.is_empty() {
            self.info_lines(ctx, x, y, &[self.dbl_result.clone()], m, t);
        }
    }

    fn page_network(&mut self, ctx: &cairo::Context, x: i32, cw: i32,
                    m: &markhor_theme::Metrics, t: &Theme) {
        // v0.0.232 depth: saved connections + forget, VPN,
        // hotspot, IP/DNS/gateway/MAC detail, proxy.
        // HostSnap only.
        let pitch = m.form_row_height;
        let mut y = page_top(m)
            + self.confirm_row(ctx, x, page_top(m), cw, m, t);
        let Some(snap) = self.snap_for("network") else {
            self.info_lines(ctx, x, y, &["Reading network…".into()], m, t);
            return;
        };
        match snap.wifi_on {
            Some(on) => {
                self.switch_row(ctx, x, y, "Wi-Fi", on,
                    "host:wifi-toggle", m, t);
                self.button(ctx, x + cw - 110, y, 110, "Rescan",
                    false, "host:wifi-rescan", m, t);
                y += pitch;
            }
            None => {
                y = self.info_lines(ctx, x, y, &[
                    "Wi-Fi power is not controllable here (no NetworkManager or rfkill).".into(),
                    "  The interface is host-managed; networks found are listed read-only.".into(),
                ], m, t) + m.section_gap;
            }
        }
        let nets = &snap.wifi_nets;
        if nets.is_empty() {
            y = self.info_lines(ctx, x, y, &[
                "No Wi-Fi networks found (nmcli/iw returned none — radio off, \
                 no adapter, or no networks in range).".into(),
            ], m, t) + m.section_gap;
        } else {
            for net in nets.iter().take(8) {
                let label = format!("{}{}  {}%  {}",
                    if net.active { "● " } else { "" }, net.ssid,
                    net.signal,
                    markhor_core::names::wifi_security_friendly(&net.security));
                let bw = (cw - 140).clamp(160, 380);
                self.button(ctx, x, y, bw, &label,
                    net.active || self.wifi_sel == net.ssid,
                    &format!("host:wifi-sel:{}", net.ssid), m, t);
                if net.active {
                    self.button(ctx, x + bw + m.spacing_sm, y, 120,
                        "Disconnect", false, "host:wifi-disconnect", m, t);
                }
                y += pitch;
            }
            if nets.len() > 8 {
                y = self.info_lines(ctx, x, y, &[
                    format!("  …and {} more networks not shown.",
                        nets.len() - 8),
                ], m, t) + m.spacing_sm;
            }
            let sel = if self.wifi_sel.is_empty() {
                nets.first().map(|n| n.ssid.clone()).unwrap_or_default()
            } else { self.wifi_sel.clone() };
            self.row_label(ctx, x, y, m, t, &format!("Join “{}”", sel));
            y += m.sidebar_row_height;
            let fw = (cw - 130).clamp(140, 340);
            self.host_field(ctx, x, y, fw, "wifi-pw",
                "Password (blank for open network)", true, m, t);
            self.button(ctx, x + fw + m.spacing_sm, y, 110, "Connect",
                true, "host:wifi-connect", m, t);
            y += pitch;
            y = self.info_lines(ctx, x, y, &[
                "Connecting uses NetworkManager (nmcli). The password is passed \
                 to nmcli only — never saved or logged by Settings.".into(),
            ], m, t) + m.section_gap;
        }
        // Saved connections (non-VPN) + forget.
        let saved: Vec<&NetConn> = snap.conns.iter()
            .filter(|c| !is_vpn_kind(&c.kind)).collect();
        self.row_label(ctx, x, y, m, t, "Saved connections");
        y += m.sidebar_row_height;
        if saved.is_empty() {
            y = self.info_lines(ctx, x, y, &[
                "  No saved connections (NetworkManager reported none).".into(),
            ], m, t) + m.spacing_sm;
        } else {
            for c in saved.iter().take(10) {
                let label = format!("{}{} · {}{}",
                    if c.active { "● " } else { "" }, c.name,
                    conn_kind_friendly(&c.kind),
                    if c.active && !c.device.is_empty() {
                        format!(" · {}", c.device)
                    } else { String::new() });
                let bw = (cw - 130).clamp(160, 400);
                self.row_label_w(ctx, x, y, bw as f64, m, t, &label);
                self.button(ctx, x + bw + m.spacing_sm, y, 110,
                    "Forget…", false,
                    &format!("host:conn-forget:{}", c.uuid), m, t);
                y += pitch;
            }
            if saved.len() > 10 {
                y = self.info_lines(ctx, x, y, &[
                    format!("  …and {} more saved connections.",
                        saved.len() - 10),
                ], m, t) + m.spacing_sm;
            }
        }
        y += m.spacing_sm;
        // VPN connections.
        let vpns: Vec<&NetConn> = snap.conns.iter()
            .filter(|c| is_vpn_kind(&c.kind)).collect();
        self.row_label(ctx, x, y, m, t, "VPN");
        y += m.sidebar_row_height;
        if vpns.is_empty() {
            y = self.info_lines(ctx, x, y, &[
                "  No VPN connections configured. Add one with your VPN \
                 provider's NetworkManager profile (nmcli connection import) — \
                 Settings does not invent VPN credentials.".into(),
            ], m, t) + m.spacing_sm;
        } else {
            for c in vpns.iter().take(8) {
                let label = format!("{}{} · {}{}",
                    if c.active { "● " } else { "" }, c.name,
                    conn_kind_friendly(&c.kind),
                    if c.active { " · Connected" } else { "" });
                let bw = (cw - 250).clamp(140, 300);
                self.row_label_w(ctx, x, y, bw as f64, m, t, &label);
                self.button(ctx, x + bw + m.spacing_sm, y, 120,
                    if c.active { "Disconnect" } else { "Connect" },
                    c.active,
                    &format!("host:vpn-{}:{}",
                        if c.active { "down" } else { "up" }, c.uuid),
                    m, t);
                self.button(ctx, x + bw + 120 + 2 * m.spacing_sm, y, 100,
                    "Forget…", false,
                    &format!("host:conn-forget:{}", c.uuid), m, t);
                y += pitch;
            }
        }
        y += m.spacing_sm;
        // Interface detail: IP / gateway / DNS / MAC.
        self.row_label(ctx, x, y, m, t, "Connection details");
        y += m.sidebar_row_height;
        let mut detail: Vec<String> = Vec::new();
        if snap.ifaces.is_empty() {
            detail.push("No network interfaces found.".into());
        }
        for i in &snap.ifaces {
            let state_word = match i.state.as_str() {
                "up" => "Connected",
                "down" => "Not connected",
                _ => "Unknown state",
            };
            let speed_word = markhor_core::names::fmt_speed_mbps(i.speed);
            detail.push(format!("{} ({}) — {}{}", i.kind, i.name,
                state_word,
                if speed_word.is_empty() { String::new() }
                else { format!(", {}", speed_word) }));
            if !i.ipv4.is_empty() {
                detail.push(format!("  IP address {}", i.ipv4));
            }
            if !i.ipv6.is_empty() {
                detail.push(format!("  IPv6 address {}", i.ipv6));
            }
            if !i.mac.is_empty() {
                detail.push(format!("  MAC address {}", i.mac));
            }
        }
        if !snap.gateway.is_empty() {
            detail.push(format!("Gateway {}", snap.gateway));
        }
        if snap.dns.is_empty() {
            detail.push("DNS servers: none reported".into());
        } else {
            detail.push(format!("DNS servers: {}", snap.dns.join(", ")));
        }
        y = self.grouped_info_lines(ctx, x, cw, y, &detail, m, t)
            + m.section_gap;
        // Hotspot.
        self.row_label(ctx, x, y, m, t, "Personal Hotspot");
        y += m.sidebar_row_height;
        if !snap.hotspot_active.is_empty() {
            y = self.info_lines(ctx, x, y, &[
                format!("  Hotspot “{}” is on — other devices can join it.",
                    snap.hotspot_active),
            ], m, t) + m.spacing_sm;
            self.button(ctx, x, y, 170, "Stop Hotspot", false,
                "host:hotspot-stop", m, t);
            y += pitch;
        } else if snap.hotspot_supported {
            let fw = (cw - 130).clamp(140, 300);
            self.host_field(ctx, x, y, fw, "hotspot-ssid",
                "Hotspot name", false, m, t);
            y += pitch;
            self.host_field(ctx, x, y, fw, "hotspot-pw",
                "Hotspot password (8+ characters)", true, m, t);
            self.button(ctx, x + fw + m.spacing_sm, y, 110,
                "Start", true, "host:hotspot-start", m, t);
            y += pitch;
            y = self.info_lines(ctx, x, y, &[
                "  Starting a hotspot disconnects Wi-Fi from its current \
                 network. The password goes to NetworkManager only.".into(),
            ], m, t) + m.spacing_sm;
        } else {
            y = self.info_lines(ctx, x, y, &[
                "  Hotspot is not available here (no Wi-Fi adapter with \
                 access-point mode, or no NetworkManager).".into(),
            ], m, t) + m.spacing_sm;
        }
        y += m.spacing_sm;
        // Proxy.
        self.row_label(ctx, x, y, m, t, "Proxy");
        y += m.sidebar_row_height;
        match &snap.proxy_mode {
            Some(mode) => {
                let label = format!("{} — change", match mode.as_str() {
                    "manual" => "Manual proxy",
                    "auto" => "Automatic (PAC)",
                    _ => "No proxy",
                });
                y += self.change_row(ctx, x, y, cw, "Proxy mode",
                    &label, "modal:proxy-mode", 160, m, t);
                let fw = (cw - 230).clamp(120, 260);
                self.host_field(ctx, x, y, fw, "proxy-host",
                    if snap.proxy_host.is_empty() {
                        "Proxy host"
                    } else { "Proxy host (saved value shown in status)" },
                    false, m, t);
                self.host_field(ctx, x + fw + m.spacing_sm, y, 90,
                    "proxy-port", "Port", false, m, t);
                self.button(ctx, x + fw + 90 + 2 * m.spacing_sm, y, 100,
                    "Apply", false, "host:proxy-apply", m, t);
                y += pitch;
                y = self.info_lines(ctx, x, y, &[
                    format!("  Saved proxy: {}:{} (GNOME proxy settings; \
                             apps that honour them use it at next launch).",
                        if snap.proxy_host.is_empty() { "—" }
                        else { &snap.proxy_host },
                        if snap.proxy_port.is_empty() { "—" }
                        else { &snap.proxy_port }),
                ], m, t) + m.spacing_sm;
            }
            None => {
                y = self.info_lines(ctx, x, y, &[
                    "  System proxy settings are not available here (no \
                     GNOME proxy schema / gsettings).".into(),
                ], m, t) + m.spacing_sm;
            }
        }
        if !snap.env_proxy.is_empty() {
            self.info_lines(ctx, x, y, &[
                format!("  Environment proxy for this session: {}",
                    snap.env_proxy),
            ], m, t);
        }
    }


    fn page_bluetooth(&mut self, ctx: &cairo::Context, x: i32, cw: i32,
                      m: &markhor_theme::Metrics, t: &Theme) {
        // v0.0.231 depth (audit C §1b): scan control +
        // discovered list, pair/trust/forget,
        // discoverable/pairable, battery. Paints from
        // HostSnap only.
        let pitch = m.form_row_height;
        let mut y = page_top(m)
            + self.confirm_row(ctx, x, page_top(m), cw, m, t);
        let Some(snap) = self.snap_for("bluetooth") else {
            self.info_lines(ctx, x, y, &[
                "Reading Bluetooth…".into(),
            ], m, t);
            return;
        };
        match snap.bt_powered {
            Some(on) => {
                self.switch_row(ctx, x, y, "Bluetooth", on,
                    "host:bt-toggle", m, t);
                y += pitch;
                if on {
                    if let Some(d) = snap.bt_discoverable {
                        y += pitch + self.switch_row(ctx, x, y,
                            "Discoverable by other devices", d,
                            "host:bt-discoverable", m, t);
                    }
                    if let Some(p) = snap.bt_pairable {
                        y += pitch + self.switch_row(ctx, x, y,
                            "Allow new pairings", p,
                            "host:bt-pairable", m, t);
                    }
                    let scanning = self.host_busy.as_deref()
                        == Some("Scan for Bluetooth devices");
                    self.button(ctx, x, y, 230,
                        if scanning { "Scanning…" }
                        else { "Scan for Devices" },
                        scanning, "host:bt-scan", m, t);
                    if !snap.bt_alias.is_empty() {
                        self.row_label_w(ctx, x + 230 + m.spacing_sm, y,
                            (cw - 230 - m.spacing_sm).max(0) as f64, m, t,
                            &format!("This device: {}", snap.bt_alias));
                    }
                    y += pitch;
                }
            }
            None => {
                y = self.info_lines(ctx, x, y, &[
                    "Bluetooth power is not readable/controllable here \
                     (no controller, or bluetoothd not reachable).".into(),
                ], m, t) + m.section_gap;
            }
        }
        let devs = &snap.bt_devs;
        if devs.is_empty() {
            if snap.bt_powered == Some(true) {
                self.info_lines(ctx, x, y, &[
                    "No Bluetooth devices known yet. Put a device in \
                     pairing mode, then Scan for Devices — found \
                     devices appear here to pair.".into(),
                ], m, t);
            }
            return;
        }
        for d in devs.iter().take(12) {
            // Battery first: if the label ellipsises,
            // it eats the kind, never the charge.
            let mut detail = match d.battery {
                Some(b) => format!("{}%", b),
                None => String::new(),
            };
            if !d.kind.is_empty() {
                if !detail.is_empty() { detail.push_str(" · "); }
                detail.push_str(&d.kind);
            }
            // Connected state is the dot + Disconnect
            // button; spelling it out ellipsised the
            // battery out of the label column.
            // MAC/trusted are secondary: the Trust/
            // Untrust button states trusted, and the
            // MAC only shows for unnamed devices, so
            // kind + battery fit the label column.
            if detail.is_empty() {
                detail = d.mac.clone();
            }
            let label = if detail.is_empty() {
                format!("{}{}",
                    if d.connected { "● " } else { "" }, d.name)
            } else {
                format!("{}{} · {}",
                    if d.connected { "● " } else { "" },
                    d.name, detail)
            };
            // Buttons wrap to a second row when the
            // label column would starve (font17).
            let bw = (cw - 300).clamp(170, 300);
            self.row_label_w(ctx, x, y, bw as f64, m, t, &label);
            let mut bx = x + bw + m.spacing_sm;
            let mut by = y;
            let mut place = |this: &mut Self, w: i32, text: &str,
                             action: String| {
                if bx + w > x + cw && bx > x + bw + m.spacing_sm {
                    bx = x + bw + m.spacing_sm;
                    by += pitch;
                }
                let w = w.max(markhor_render::text_size(ctx, &m.font_family,
                    m.font_size, markhor_render::Weight::Normal, text).0 as i32
                    + 24);
            this.button(ctx, bx, by, w, text, false, &action, m, t);
                bx += w + m.spacing_xs;
            };
            if d.connected {
                place(self, 110, "Disconnect",
                    format!("host:bt-disconnect:{}", d.mac));
            } else {
                if !d.paired {
                    place(self, 70, "Pair",
                        format!("host:bt-pair:{}", d.mac));
                }
                place(self, 90, "Connect",
                    format!("host:bt-connect:{}", d.mac));
            }
            place(self, 90, if d.trusted { "Untrust" } else { "Trust" },
                format!("host:bt-trust:{}", d.mac));
            place(self, 80, "Forget…",
                format!("host:bt-forget:{}", d.mac));
            y = by + pitch;
        }
        if devs.len() > 12 {
            y = self.info_lines(ctx, x, y, &[
                format!("  …and {} more devices not shown.",
                    devs.len() - 12),
            ], m, t) + m.spacing_sm;
        }
        self.info_lines(ctx, x, y + m.spacing_xs, &[
            "Pair/connect/trust use the system Bluetooth service. \
             Trusted devices may reconnect without asking. A device \
             asking for a PIN/passkey confirms on the device itself.".into(),
        ], m, t);
    }

    fn page_sound(&mut self, ctx: &cairo::Context, x: i32, cw: i32,
                  m: &markhor_theme::Metrics, t: &Theme) {
        // v0.0.231 depth (audit C §1b): input device +
        // level, balance, per-app volume, port
        // selection, alert sound. HostSnap only.
        let pitch = m.form_row_height;
        let mut y = page_top(m);
        let Some(snap) = self.snap_for("sound") else {
            self.info_lines(ctx, x, y, &["Reading sound…".into()], m, t);
            return;
        };
        match snap.snd_vol {
            Some(vol) => {
                self.te_slider(ctx, x, y, cw, "Output volume", vol as f64,
                    0.0, 100.0, &format!("{}%", vol), "hslider:volume", m, t);
                y += pitch;
                self.switch_row(ctx, x, y, "Mute output", snap.snd_muted,
                    "host:mute-toggle", m, t);
                y += pitch;
                let balance = snap.sinks.iter().find(|d| d.is_default)
                    .and_then(|d| markhor_core::balance_from_channels(&d.channels))
                    .unwrap_or(0);
                let bal_label = if balance == 0 { "Centre".to_string() }
                    else if balance < 0 { format!("{}% L", -balance) }
                    else { format!("{}% R", balance) };
                self.te_slider(ctx, x, y, cw, "Balance",
                    balance as f64, -100.0, 100.0, &bal_label,
                    "hslider:balance", m, t);
                y += pitch;
            }
            None => {
                y = self.info_lines(ctx, x, y, &[
                    "No sound service found — volume cannot be changed here.".into(),
                ], m, t) + m.section_gap;
            }
        }
        // Output device + port.
        if snap.sinks.is_empty() {
            y = self.info_lines(ctx, x, y, &[
                "Output device: none reported.".into(),
            ], m, t) + m.spacing_sm;
        } else {
            let cur = snap.sinks.iter().find(|d| d.is_default)
                .map(|d| d.desc.clone())
                .unwrap_or_else(|| "Default".into());
            let label = format!("{} — change", cur);
            y += self.change_row(ctx, x, y, cw, "Output device",
                &label, "modal:sound-sink", 160, m, t);
            if let Some(d) = snap.sinks.iter().find(|d| d.is_default) {
                if d.ports.len() > 1 {
                    let port = d.ports.iter()
                        .find(|(id, _, _)| *id == d.active_port)
                        .map(|(_, desc, _)| desc.clone())
                        .unwrap_or_else(|| "Default port".into());
                    let label = format!("{} — change", port);
                    y += self.change_row(ctx, x, y, cw, "Output port",
                        &label, "modal:sound-port-out", 160, m, t);
                }
            }
        }
        y += m.spacing_sm;
        // Input device + level + port.
        match snap.in_vol {
            Some(vol) => {
                self.te_slider(ctx, x, y, cw, "Input level", vol as f64,
                    0.0, 100.0, &format!("{}%", vol),
                    "hslider:input-volume", m, t);
                y += pitch;
                self.switch_row(ctx, x, y, "Mute microphone",
                    snap.in_muted, "host:input-mute-toggle", m, t);
                y += pitch;
            }
            None => {
                y = self.info_lines(ctx, x, y, &[
                    "Input level: no microphone service reported.".into(),
                ], m, t) + m.spacing_sm;
            }
        }
        if snap.sources.is_empty() {
            y = self.info_lines(ctx, x, y, &[
                "Input device: none reported.".into(),
            ], m, t) + m.spacing_sm;
        } else {
            let cur = snap.sources.iter().find(|d| d.is_default)
                .map(|d| d.desc.clone())
                .unwrap_or_else(|| "Default".into());
            let label = format!("{} — change", cur);
            y += self.change_row(ctx, x, y, cw, "Input device",
                &label, "modal:sound-source", 160, m, t);
            if let Some(d) = snap.sources.iter().find(|d| d.is_default) {
                if d.ports.len() > 1 {
                    let port = d.ports.iter()
                        .find(|(id, _, _)| *id == d.active_port)
                        .map(|(_, desc, _)| desc.clone())
                        .unwrap_or_else(|| "Default port".into());
                    let label = format!("{} — change", port);
                    y += self.change_row(ctx, x, y, cw, "Input port",
                        &label, "modal:sound-port-in", 160, m, t);
                }
            }
        }
        y += m.spacing_sm;
        // Per-app volume.
        self.row_label(ctx, x, y, m, t, "App volume");
        y += m.sidebar_row_height;
        if snap.snd_apps.is_empty() {
            y = self.info_lines(ctx, x, y, &[
                "  Nothing is playing right now.".into(),
            ], m, t) + m.spacing_sm;
        } else {
            for a in snap.snd_apps.iter().take(6) {
                self.te_slider(ctx, x, y, cw - 110, &a.app,
                    a.volume as f64, 0.0, 100.0,
                    &format!("{}%", a.volume),
                    &format!("hslider:app-vol:{}", a.id), m, t);
                self.button(ctx, x + cw - 100, y, 100,
                    if a.muted { "Unmute" } else { "Mute" }, a.muted,
                    &format!("host:app-mute:{}", a.id), m, t);
                y += pitch;
            }
            if snap.snd_apps.len() > 6 {
                y = self.info_lines(ctx, x, y, &[
                    format!("  …and {} more playing apps.",
                        snap.snd_apps.len() - 6),
                ], m, t) + m.spacing_sm;
            }
        }
        // Alert sound + bell.
        let sv = markhor_core::read_toml_json(&markhor_core::config_file("sound.toml"));
        let alert = sv.get("alert_sound").and_then(|v| v.as_str())
            .unwrap_or("").to_string();
        if snap.alert_sounds.is_empty() {
            y = self.info_lines(ctx, x, y, &[
                "Alert sound: no system sounds installed \
                 (/usr/share/sounds).".into(),
            ], m, t) + m.spacing_sm;
        } else {
            let cur = if alert.is_empty() {
                "System default".to_string()
            } else {
                markhor_core::names::prettify_name(
                    alert.trim_end_matches(".oga")
                        .trim_end_matches(".ogg")
                        .trim_end_matches(".wav"))
            };
            let label = format!("{} — change", cur);
            y += self.change_row(ctx, x, y, cw, "Alert sound",
                &label, "modal:alert-sound", 160, m, t);
            self.button(ctx, x, y, 170, "Play Alert Sound", false,
                "host:alert-play", m, t);
            y += pitch;
        }
        let bell = sv.get("bell").and_then(|v| v.as_bool()).unwrap_or(true);
        self.switch_row(ctx, x, y, "Audible bell", bell, "bell", m, t);
        y += pitch;
        // Batch 6: UI sounds + startup chime, both off by
        // default (opt-in; silence unless enabled).
        let ui_sounds = sv.get("ui_sounds").and_then(|v| v.as_bool()).unwrap_or(false);
        self.switch_row(ctx, x, y, "User interface sounds", ui_sounds, "ui-sounds", m, t);
        y += pitch;
        let chime = sv.get("startup_chime").and_then(|v| v.as_bool()).unwrap_or(false);
        self.switch_row(ctx, x, y, "Startup chime", chime, "startup-chime", m, t);
        y += pitch;
        self.button(ctx, x, y, 170, "Play Chime", false, "host:chime-play", m, t);
        y += pitch;
        self.info_lines(ctx, x, y, &[
            "Volume, devices, ports and app levels use the system \
             sound service. The alert sound is saved in sound.toml \
             and played for alerts.".into(),
        ], m, t);
    }

    fn page_displays(&mut self, ctx: &cairo::Context, x: i32, cw: i32,
                     m: &markhor_theme::Metrics, t: &Theme) {
        // v0.0.231 depth (audit C §1b): ALL outputs,
        // refresh Hz in the mode choice, scale,
        // rotation, primary, mirror/extend arrange,
        // 15 s revert timer on every change.
        let pitch = m.form_row_height;
        let mut y = page_top(m);
        let Some(snap) = self.snap_for("displays") else {
            self.info_lines(ctx, x, y, &["Reading displays…".into()], m, t);
            return;
        };
        let dv = markhor_core::read_toml_json(&markhor_core::config_file("display.toml"));
        let saved_scale = xrandr_scale_to_ui(dv.get("scale").and_then(|v| v.as_f64()).unwrap_or(1.0));
        if let Some(disp) = self.disp_confirm.clone() {
            let secs = disp.deadline
                .saturating_duration_since(std::time::Instant::now())
                .as_secs() as i64 + 1;
            let extra = self.standalone_row(ctx, x, y, cw, m, t, &format!(
                "Keep {}? Reverting to {} in {}s if not confirmed.",
                disp.label, disp.revert_label, secs.max(0)));
            y += m.sidebar_row_height + extra;
            self.button(ctx, x, y, 170, "Keep this setting", true,
                "host:disp-keep", m, t);
            self.button(ctx, x + 170 + m.spacing_sm, y, 130, "Revert now",
                false, "host:disp-revert", m, t);
            y += pitch;
        }
        let connected: Vec<&OutputInfo> = snap.outputs.iter()
            .filter(|o| o.connected).collect();
        if connected.is_empty() {
            y = self.info_lines(ctx, x, y, &[
                "No displays reported (xrandr unavailable or no \
                 connected output).".into(),
            ], m, t) + m.section_gap;
        }
        for o in &connected {
            let friendly = display_friendly(&o.name);
            let title = if friendly.contains(&o.name) {
                format!("{}{}", friendly,
                    if o.primary { " · main display" } else { "" })
            } else {
                format!("{}{}  ({})", friendly,
                    if o.primary { " · main display" } else { "" },
                    o.name)
            };
            self.row_label_w(ctx, x, y, cw as f64, m, t, &title);
            y += m.sidebar_row_height;
            let cur = if o.current.is_empty() {
                "Off / no mode set".to_string()
            } else {
                format!("{} · at {},{} · {}",
                    markhor_core::names::resolution_friendly(
                        &o.current, o.current_hz),
                    o.pos.0, o.pos.1,
                    match o.rotation.as_str() {
                        "left" => "rotated left",
                        "right" => "rotated right",
                        "inverted" => "upside down",
                        _ => "normal orientation",
                    })
            };
            y = self.info_lines(ctx, x, y, &[
                format!("  {}", cur),
            ], m, t) + m.spacing_xs;
            // Action buttons wrap as needed.
            let mut bx = x;
            let mut by = y;
            let mut place = |this: &mut Self, w: i32, text: &str,
                             action: String| {
                if bx + w > x + cw && bx > x {
                    bx = x;
                    by += pitch;
                }
                let w = w.max(markhor_render::text_size(ctx, &m.font_family,
                    m.font_size, markhor_render::Weight::Normal, text).0 as i32
                    + 24);
                this.button(ctx, bx, by, w, text, false, &action, m, t);
                bx += w + m.spacing_xs;
            };
            if !o.modes.is_empty() {
                place(self, 150, "Resolution…",
                    format!("modal:display-mode:{}", o.name));
            }
            place(self, 110, "Rotation…",
                format!("modal:display-rotation:{}", o.name));
            if !o.primary && connected.len() > 1 {
                place(self, 140, "Make Main Display",
                    format!("host:disp-primary:{}", o.name));
            }
            if connected.len() > 1 {
                place(self, 130, "Arrange…",
                    format!("modal:display-arrange:{}", o.name));
            }
            y = by + pitch + m.spacing_sm;
        }
        let disconnected: Vec<&OutputInfo> = snap.outputs.iter()
            .filter(|o| !o.connected).collect();
        if !disconnected.is_empty() {
            let names: Vec<String> = disconnected.iter()
                .map(|o| display_friendly(&o.name)).collect();
            y = self.info_lines(ctx, x, y, &[
                format!("Not connected: {}", names.join(", ")),
            ], m, t) + m.spacing_sm;
        }
        self.row_label(ctx, x, y, m, t, "Scaling (main display)");
        y += m.sidebar_row_height;
        let mut bx = x;
        for (label, val) in [("75%", 0.75), ("100%", 1.0), ("125%", 1.25),
                             ("150%", 1.5), ("200%", 2.0)] {
            let bw = (markhor_render::text_size(ctx, &m.font_family,
                m.font_size, markhor_render::Weight::Normal, label)
                .0.ceil() as i32 + 2 * m.spacing_lg).max(74);
            if bx + bw > x + cw && bx > x { bx = x; y += pitch; }
            self.button(ctx, bx, y, bw, label,
                (saved_scale - val).abs() < 0.01,
                &format!("disp-scale:{}", val), m, t);
            bx += bw + m.spacing_sm;
        }
        y += pitch + m.section_gap;
        match snap.brightness {
            Some(pct) => {
                self.te_slider(ctx, x, y, cw, "Brightness", pct as f64,
                    1.0, 100.0, &format!("{}%", pct),
                    "hslider:brightness", m, t);
                y += pitch;
            }
            None => {
                y = self.info_lines(ctx, x, y, &[
                    "Brightness: no backlight device on this machine \
                     (normal for a desktop/VM/RDP session).".into(),
                ], m, t) + m.section_gap;
            }
        }
        self.info_lines(ctx, x, y, &[
            "Resolution, scaling, rotation, arrangement and \
             main-display changes apply at once and must be \
             confirmed within 15 seconds or they revert; kept \
             settings are re-applied at login. Larger scaling \
             percentages make everything bigger.".into(),
        ], m, t);
    }

    /// v0.0.248 Login Screen (owner order): restructure
    /// and customise the login screen — box position,
    /// style, user picture, clock, wallpaper, logo,
    /// power buttons, greeting, accent. Every control
    /// writes login.toml, which markhor-lock reads on
    /// every draw; multi-value fields open the preview
    /// modal (Apply/Cancel, cancel writes nothing).
    /// Honest scope, said on the page: this is
    /// Markhor's own lock screen; the LightDM greeter
    /// before login is LightDM's, Markhor ships no
    /// greeter of its own yet.
    fn page_login_screen(&mut self, ctx: &cairo::Context, x: i32, cw: i32,
                         m: &markhor_theme::Metrics, t: &Theme) {
        let c = markhor_core::login::LoginCfg::load();
        let pitch = m.form_row_height;
        let mut y = page_top(m);
        let pw = cw.min(440);
        let ph = pw * 9 / 16;
        paint_login_preview(ctx, (x, y, pw, ph), &c, m, t);
        y += ph + m.spacing_md;
        let loff = control_col_off(ctx,
            &["Login box position", "Horizontal offset",
              "Custom picture", "Password field"], 200, m)
            .min((cw - 180).max(140));
        macro_rules! choice {
            ($label:expr, $key:expr) => {{
                let text = format!("{} — change",
                    login_value_label($key, c.get_str($key)));
                y += self.change_row(ctx, x, y, cw, $label, &text,
                    &format!("modal:login:{}", $key), loff, m, t);
            }};
        }
        macro_rules! stepper {
            ($label:expr, $key:expr, $value:expr) => {{
                self.row_label_w(ctx, x, y,
                    (loff - m.label_control_gap).max(0) as f64, m, t, $label);
                self.stepper_at(ctx, x + loff, y, &$value,
                    &format!("login-step:{}:-", $key),
                    &format!("login-step:{}:+", $key), m, t);
                y += pitch;
            }};
        }
        macro_rules! switch {
            ($label:expr, $key:expr, $on:expr) => {{
                let extra = self.switch_row(ctx, x, y, $label, $on,
                    &format!("login-toggle:{}", $key), m, t);
                y += pitch + extra;
            }};
        }
        // v0.0.249 one-click presets (personal greeting /
        // picture / wallpaper / accent are kept).
        self.row_label(ctx, x, y, m, t, "Presets");
        y += m.sidebar_row_height;
        y = self.button_flow(ctx, x, y, cw, &[
            ("Classic", "login-preset:classic", false),
            ("Centre Card", "login-preset:centre-card", false),
            ("Left Minimal", "login-preset:left-minimal", false),
            ("Minimal", "login-preset:minimal", false),
        ], m, t);
        choice!("Spacing", "density");
        choice!("Login box position", "position");
        stepper!("Horizontal offset", "offset_x", format!("{} px", c.offset_x));
        stepper!("Vertical offset", "offset_y", format!("{} px", c.offset_y));
        choice!("Box style", "style");
        choice!("Column alignment", "alignment");
        stepper!("Box opacity", "box_opacity", format!("{}%", (c.box_opacity * 100.0).round() as i32));
        stepper!("Box corner radius", "box_radius", format!("{} px", c.box_radius as i32));
        switch!("Show user picture", "show_avatar", c.show_avatar);
        stepper!("Picture size", "avatar_size", format!("{} px", c.avatar_size));
        choice!("Picture shape", "avatar_shape");
        choice!("Picture ring", "avatar_ring");
        self.row_label_w(ctx, x, y, (loff - m.label_control_gap).max(0) as f64, m, t, "Custom picture");
        let mut items = vec![("Choose…", "login-pick-avatar", false)];
        if !c.avatar_image.is_empty() { items.push(("Clear", "login-clear-avatar", false)); }
        y = self.button_flow(ctx, x + loff, y, (cw - loff).max(80), &items, m, t);
        switch!("Show user name", "show_username", c.show_username);
        self.row_label_w(ctx, x, y, (loff - m.label_control_gap).max(0) as f64, m, t, "Greeting");
        let save_w = (markhor_render::text_size(ctx, &m.font_family,
            m.font_size, markhor_render::Weight::Normal, "Save")
            .0.ceil() as i32 + 2 * m.spacing_lg).max(70);
        let field_w = (cw - loff - save_w - m.spacing_sm).clamp(90, 320);
        self.host_field(ctx, x + loff, y, field_w, "login-greeting",
            "Optional greeting text", false, m, t);
        self.button(ctx, x + loff + field_w + m.spacing_sm, y, save_w,
            "Save", false, "login-greeting-save", m, t);
        y += pitch;
        choice!("Password field", "input_style");
        choice!("Clock position", "clock_position");
        choice!("Clock format", "clock_format");
        choice!("Clock size", "clock_size");
        choice!("Clock weight", "clock_weight");
        choice!("Clock font", "clock_font");
        switch!("Show seconds", "clock_seconds", c.clock_seconds);
        switch!("Show date", "show_date", c.show_date);
        choice!("Date format", "date_format");
        choice!("Background", "background");
        self.row_label_w(ctx, x, y, (loff - m.label_control_gap).max(0) as f64, m, t, "Own wallpaper");
        let mut items = vec![("Choose…", "login-pick-wallpaper", false)];
        if !c.wallpaper_image.is_empty() { items.push(("Clear", "login-clear-wallpaper", false)); }
        y = self.button_flow(ctx, x + loff, y, (cw - loff).max(80), &items, m, t);
        switch!("Blur wallpaper", "wallpaper_blur", c.wallpaper_blur);
        stepper!("Dim wallpaper", "wallpaper_dim", format!("{}%", (c.wallpaper_dim * 100.0).round() as i32));
        switch!("Show Markhor logo", "show_logo", c.show_logo);
        stepper!("Logo size", "logo_size", format!("{} px", c.logo_size));
        choice!("Logo position", "logo_position");
        choice!("Logo style", "logo_variant");
        switch!("Sleep / Restart / Shut Down buttons", "show_power", c.show_power);
        switch!("Keyboard layout", "show_keyboard", c.show_keyboard);
        switch!("Session name", "show_session", c.show_session);
        choice!("Accent", "accent");
        y = self.button_flow(ctx, x, y, cw, &[
            ("Lock Now to See It", "host:lock-now", false),
            ("Reset Defaults", "login-reset", false),
        ], m, t);
        let lines = [
            "These settings shape Markhor's own lock screen,".to_string(),
            "  applied live. Markhor also ships its own".to_string(),
            "  LightDM greeter (markhor-greeter) for the".to_string(),
            "  screen before you log in, but it is opt-in:".to_string(),
            "  an administrator enables it in LightDM's".to_string(),
            "  config (see /usr/share/markhor/greeter/README);".to_string(),
            "  it is never switched on behind your back.".to_string(),
        ];
        let end = self.info_lines(ctx, x, y, &lines, m, t);
        self.content_bottom = self.content_bottom.max(end);
    }

    /// v0.0.248 login.toml dispatch. Returns true when
    /// the action was a login action.
    fn login_dispatch(&mut self, action: &str) -> bool {
        let c = markhor_core::login::LoginCfg::load();
        if let Some(rest) = action.strip_prefix("login-set:") {
            if let Some((key, value)) = rest.split_once(':') {
                let mut probe = c.clone();
                if probe.set_str(key, value)
                    && login_choices(key).1.iter().any(|(v, _, _)| *v == value) {
                    self.cfg_set("login.toml", key, serde_json::json!(value));
                    // S14-243 follow-up: clock format is the
                    // one system choice (panel.toml clock_24h,
                    // read by menu bar/saver/widgets/Clock and,
                    // via LoginCfg::load, the lock itself).
                    // Writing only login.toml here was silently
                    // overridden once Date & Time had been set.
                    if key == "clock_format" {
                        self.cfg_set("panel.toml", "clock_24h",
                            serde_json::json!(value == "24"));
                    }
                    self.status = format!("{}: {}",
                        login_choices(key).0, login_value_label(key, value));
                    println!("SETTINGS_LOGIN set {}={}", key, value);
                }
            }
        } else if let Some(key) = action.strip_prefix("login-toggle:") {
            let cur = match key {
                "show_avatar" => c.show_avatar,
                "show_username" => c.show_username,
                "show_date" => c.show_date,
                "wallpaper_blur" => c.wallpaper_blur,
                "show_logo" => c.show_logo,
                "show_power" => c.show_power,
                "clock_seconds" => c.clock_seconds,
                "show_keyboard" => c.show_keyboard,
                "show_session" => c.show_session,
                _ => return true,
            };
            self.cfg_set("login.toml", key, serde_json::json!(!cur));
            self.status = format!("Login screen {} {}",
                key.replace('_', " "), if !cur { "on" } else { "off" });
            println!("SETTINGS_LOGIN toggle {}={}", key, !cur);
        } else if let Some(rest) = action.strip_prefix("login-step:") {
            let (key, dir) = rest.rsplit_once(':').unwrap_or((rest, "+"));
            let d = if dir == "-" { -1.0 } else { 1.0 };
            let (value, shown): (serde_json::Value, String) = match key {
                "offset_x" => { let v = (c.offset_x + 20 * d as i32).clamp(-600, 600);
                    (serde_json::json!(v), format!("{} px", v)) }
                "offset_y" => { let v = (c.offset_y + 20 * d as i32).clamp(-400, 400);
                    (serde_json::json!(v), format!("{} px", v)) }
                "box_opacity" => { let v = ((c.box_opacity + 0.05 * d) * 100.0).round() / 100.0;
                    let v = v.clamp(0.15, 1.0);
                    (serde_json::json!(v), format!("{}%", (v * 100.0) as i32)) }
                "box_radius" => { let v = (c.box_radius + 4.0 * d).clamp(0.0, 48.0);
                    (serde_json::json!(v), format!("{} px", v as i32)) }
                "avatar_size" => { let v = (c.avatar_size + 8 * d as i32).clamp(40, 160);
                    (serde_json::json!(v), format!("{} px", v)) }
                "wallpaper_dim" => { let v = ((c.wallpaper_dim + 0.05 * d) * 100.0).round() / 100.0;
                    let v = v.clamp(0.0, 0.85);
                    (serde_json::json!(v), format!("{}%", (v * 100.0) as i32)) }
                "logo_size" => { let v = (c.logo_size + 8 * d as i32).clamp(24, 128);
                    (serde_json::json!(v), format!("{} px", v)) }
                _ => return true,
            };
            self.cfg_set("login.toml", key, value);
            self.status = format!("Login screen {}: {}", key.replace('_', " "), shown);
            println!("SETTINGS_LOGIN step {} {}", key, shown);
        } else if action == "login-pick-avatar" || action == "login-pick-wallpaper" {
            let home = markhor_core::home_dir();
            let start = if home.join("Pictures").is_dir() {
                home.join("Pictures") } else { home };
            let mut spec = markhor_appkit::PanelSpec::open_file(
                if action == "login-pick-avatar" { "Choose a Picture" }
                else { "Choose a Login Wallpaper" }, start);
            spec.extensions = markhor_theme::wallpaper::IMAGE_EXTS
                .iter().map(|e| e.to_string()).collect();
            spec.filter_label = "Images".into();
            spec.choose_label = "Choose".into();
            self.panel_purpose = if action == "login-pick-avatar" { 4 } else { 5 };
            self.panel = Some(markhor_appkit::OpenPanel::new(spec));
            self.log_panel();
        } else if action == "login-clear-avatar" {
            self.cfg_set("login.toml", "avatar_image", serde_json::json!(""));
            self.status = "Login picture: account picture or initial".into();
        } else if action == "login-clear-wallpaper" {
            self.cfg_set("login.toml", "wallpaper_image", serde_json::json!(""));
            self.status = "Login wallpaper: desktop wallpaper".into();
        } else if action == "login-greeting-save" {
            let text: String = self.login_greeting.trim().chars().take(80).collect();
            self.cfg_set("login.toml", "greeting", serde_json::json!(text));
            self.status = if text.is_empty() { "Greeting cleared".into() }
                else { format!("Greeting: {}", text) };
            println!("SETTINGS_LOGIN greeting={:?}", text);
        } else if let Some(name) = action.strip_prefix("login-preset:") {
            let mut cfg = c.clone();
            if cfg.apply_preset(name) {
                let path = markhor_core::config_file("login.toml");
                let _ = markhor_core::write_toml_json(&path, &cfg.to_value());
                self.status = format!("Login preset: {}", name.replace('-', " "));
                println!("SETTINGS_LOGIN preset {}", name);
            }
        } else if action == "login-reset" {
            let path = markhor_core::config_file("login.toml");
            let _ = markhor_core::write_toml_json(&path, &serde_json::json!({}));
            self.login_greeting.clear();
            self.login_greeting_c = 0;
            self.status = "Login screen back to the classic look".into();
            println!("SETTINGS_LOGIN reset");
        } else {
            return false;
        }
        self.draw();
        true
    }

    fn page_battery(&mut self, ctx: &cairo::Context, x: i32, cw: i32,
                    m: &markhor_theme::Metrics, t: &Theme) {
        // v0.0.232 depth: capacity/cycles/voltage/temp,
        // charge limit where sysfs exposes it, low-power
        // automation state. HostSnap only.
        let pitch = m.form_row_height;
        let mut y = page_top(m);
        let Some(snap) = self.snap_for("battery") else {
            self.info_lines(ctx, x, y, &["Reading battery…".into()], m, t);
            return;
        };
        y = self.grouped_info_lines(ctx, x, cw, y, &snap.batt_lines, m, t)
            + m.section_gap;
        if snap.ppd_present {
            let cur = snap.power_profile.clone().unwrap_or_default();
            let label = format!("{} — change",
                markhor_core::names::power_profile_friendly(&cur));
            y += self.change_row(ctx, x, y, cw, "Power profile",
                &label, "modal:power-profile", 200, m, t);
        } else {
            y = self.info_lines(ctx, x, y, &[
                "Power profiles are not available on this machine — no \
                 Performance/Balanced/Power Saver switching.".into(),
            ], m, t) + m.section_gap;
        }
        // Charge limit.
        match snap.charge_limit {
            Some(limit) => {
                self.te_slider(ctx, x, y, cw, "Charge limit",
                    limit as f64, 50.0, 100.0,
                    &format!("{}%", limit), "hslider:charge-limit", m, t);
                y += pitch;
                y = self.info_lines(ctx, x, y, &[
                    "  Charging stops at the limit (administrator \
                     authentication; hardware charge_control_end_threshold).".into(),
                ], m, t) + m.spacing_sm;
            }
            None => {
                y = self.info_lines(ctx, x, y, &[
                    "Charge limit is not supported by this battery \
                     (no charge_control_end_threshold in sysfs).".into(),
                ], m, t) + m.spacing_sm;
            }
        }
        // Low-power automation.
        let bv = markhor_core::read_toml_json(&markhor_core::config_file("battery.toml"));
        let auto = bv.get("low_power_auto").and_then(|v| v.as_bool())
            .unwrap_or(false);
        let threshold = bv.get("low_power_threshold")
            .and_then(|v| v.as_i64()).unwrap_or(20);
        if snap.ppd_present && snap.batt_present {
            y += pitch + self.switch_row(ctx, x, y, "Low Power Mode automatically",
                auto, "host:low-power-auto", m, t);
            self.row_label(ctx, x, y, m, t, "Switch at or below");
            self.button(ctx, x + 260, y, 30, "−", false,
                "host:low-power-threshold:-", m, t);
            markhor_render::draw_text_box_vcenter(ctx, (x + 298) as f64,
                y as f64, 70.0, m.settings_control_height as f64,
                &m.font_family, m.font_size, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text),
                &format!("{}%", threshold), true);
            self.button(ctx, x + 376, y, 30, "+", false,
                "host:low-power-threshold:+", m, t);
            y += pitch;
            y = self.info_lines(ctx, x, y, &[
                "  markhor-session switches to the Power Saver profile once \
                 when discharging at/below the threshold, and re-arms \
                 when charging or recovered.".into(),
            ], m, t) + m.spacing_sm;
        } else {
            y = self.info_lines(ctx, x, y, &[
                "Low Power Mode automation needs a battery and \
                 power-profiles-daemon — not available here.".into(),
            ], m, t) + m.spacing_sm;
        }
        // Sleep/idle timers: the real lock.toml tokens.
        let lv = markhor_core::read_toml_json(&markhor_core::config_file("lock.toml"));
        let fmt_min = |v: f64| if v <= 0.0 { "Never".to_string() }
            else { format!("{} min", v as i64) };
        for (label, key, act) in [
            ("Lock screen after idle", "lock_idle_minutes", "lockidle"),
            ("Screen saver after idle", "saver_idle_minutes", "saveridle"),
        ] {
            let val = lv.get(key).and_then(|v| v.as_f64()).unwrap_or(0.0);
            self.row_label(ctx, x, y, m, t, label);
            self.button(ctx, x + 260, y, 30, "−", false,
                &format!("{}:-", act), m, t);
            markhor_render::draw_text_box_vcenter(ctx, (x + 298) as f64,
                y as f64, 70.0, m.settings_control_height as f64,
                &m.font_family, m.font_size, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text), &fmt_min(val), true);
            self.button(ctx, x + 376, y, 30, "+", false,
                &format!("{}:+", act), m, t);
            y += pitch;
        }
        self.info_lines(ctx, x, y, &[
            "Idle timers apply live. A system suspend-after-idle timer \
             is not wired (host-managed) — named here rather than faked.".into(),
        ], m, t);
    }


    fn page_storage(&mut self, ctx: &cairo::Context, x: i32, cw: i32,
                    m: &markhor_theme::Metrics, t: &Theme) {
        // v0.0.231 depth (owner's example, audit C
        // §1b): usage breakdown bar, disk/partition
        // detail, SMART, label rename, filesystem
        // check, safe grow + resize guidance, LUKS
        // unlock/lock, cleanup suggestions. HostSnap
        // only; destructive paths confirm + polkit.
        let pitch = m.form_row_height;
        let mut y = page_top(m)
            + self.confirm_row(ctx, x, page_top(m), cw, m, t);
        let Some(snap) = self.snap_for("storage") else {
            self.info_lines(ctx, x, y, &[
                "Reading disks and measuring usage…".into(),
            ], m, t);
            return;
        };
        // Usage breakdown bar for the system volume.
        if snap.usage_total > 0 {
            self.row_label_w(ctx, x, y, cw as f64, m, t, &format!(
                "System volume — {} used of {} ({} free)",
                fmt_bytes(snap.usage_used), fmt_bytes(snap.usage_total),
                fmt_bytes(snap.usage_free)));
            y += m.sidebar_row_height;
            let (system, apps, users, other) = snap.usage_cats;
            let segs: [(&str, u64, Rgba); 5] = [
                ("System", system, Rgba(0.55, 0.55, 0.60, 1.0)),
                ("Apps", apps, Rgba(0.04, 0.52, 1.0, 1.0)),
                ("Users", users, Rgba(0.19, 0.82, 0.35, 1.0)),
                ("Other", other, Rgba(1.0, 0.62, 0.04, 1.0)),
                ("Free", snap.usage_free,
                 t.colors.c(&t.colors.border).with_alpha(0.45)),
            ];
            let bar_h = 14;
            markhor_render::fill_rounded(ctx, x as f64, y as f64, cw as f64,
                bar_h as f64, 7.0,
                t.colors.c(&t.colors.border).with_alpha(0.35));
            let mut sx = x as f64;
            for (_, bytes, col) in &segs {
                let w = cw as f64 * (*bytes as f64)
                    / (snap.usage_total.max(1) as f64);
                if w >= 1.0 {
                    ctx.save().unwrap();
                    ctx.rectangle(sx, y as f64, w, bar_h as f64);
                    ctx.clip();
                    markhor_render::fill_rounded(ctx, x as f64, y as f64,
                        cw as f64, bar_h as f64, 7.0, *col);
                    ctx.restore().unwrap();
                }
                sx += w;
            }
            y += bar_h + m.spacing_xs;
            let legend: Vec<String> = segs.iter()
                .filter(|(_, b, _)| *b > 0)
                .map(|(name, b, _)| format!("{} {}", name, fmt_bytes(*b)))
                .collect();
            y = self.info_lines(ctx, x, y, &[
                format!("  {}", legend.join(" · ")),
                "  Approximate: measured with du (System = /etc+/var+/boot, \
                 Apps = /usr+/opt, Users = your home folder).".into(),
            ], m, t) + m.spacing_sm;
        }
        // Disk / partition list.
        let disks = &snap.disks;
        if disks.is_empty() {
            y = self.info_lines(ctx, x, y, &[
                "No disks reported (lsblk missing or returned nothing).".into(),
            ], m, t) + m.section_gap;
        } else {
            for d in disks.iter().take(16) {
                let indent = d.depth as i32 * m.spacing_lg;
                let label = disk_friendly_label(d);
                let bw = (cw - indent - 260).clamp(150, 320);
                self.row_label_w(ctx, x + indent, y, bw as f64, m, t,
                    &label);
                let mut bx = x + indent + bw + m.spacing_xs;
                let mut by = y;
                let dev = format!("/dev/{}", d.name);
                let mut place = |this: &mut Self, w: i32, text: &str,
                                 action: String| {
                    if bx + w > x + cw && bx > x + indent + bw + m.spacing_xs {
                        bx = x + indent + bw + m.spacing_xs;
                        by += pitch;
                    }
                    let w = w.max(markhor_render::text_size(ctx, &m.font_family,
                    m.font_size, markhor_render::Weight::Normal, text).0 as i32
                    + 24);
                this.button(ctx, bx, by, w, text, false, &action, m, t);
                    bx += w + m.spacing_xs;
                };
                place(self, 76, "Details",
                    format!("host:disk-detail:{}", dev));
                // S14-269/258: destructive and disk-service
                // buttons exist only where they are safe
                // and the backend exists. A protected row
                // says so in Details; it never offers
                // Format/Unmount/Power Off.
                if snap.udisks_present
                    && (d.typ == "part" || d.typ == "disk")
                {
                    if d.mounts.is_empty() && !d.fstype.is_empty()
                        && !matches!(d.fstype.as_str(),
                            "crypto_LUKS" | "swap" | "LVM2_member"
                            | "linux_raid_member" | "zfs_member")
                    {
                        place(self, 70, "Mount",
                            format!("host:mount:{}", dev));
                    }
                    if !d.mounts.is_empty()
                        && unmount_refusal(d).is_none()
                    {
                        place(self, 84, "Unmount",
                            format!("host:unmount:{}", dev));
                    }
                    if poweroff_refusal(d).is_none() {
                        place(self, 64, "Eject",
                            format!("host:eject:{}", dev));
                    }
                }
                if d.typ == "part"
                    && format_refusal(disks, d).is_none()
                {
                    place(self, 84, "Format…",
                        format!("modal:format:{}", dev));
                }
                y = by + pitch;
                // Selected detail card.
                if self.storage_sel == dev {
                    y = self.storage_detail(ctx, x, y, cw, d, &snap, m, t);
                }
            }
            if disks.len() > 16 {
                y = self.info_lines(ctx, x, y, &[
                    format!("  …and {} more volumes not shown.",
                        disks.len() - 16),
                ], m, t) + m.spacing_sm;
            }
            // S14-259: real partition-table info per disk.
            let tables: Vec<String> = disks.iter()
                .filter(|d| d.typ == "disk")
                .map(|d| format!("  {} — {} partition table, {} partitions{}",
                    disk_friendly_label(d),
                    if d.pttype.is_empty() { "no".into() }
                    else { d.pttype.to_uppercase() },
                    disks.iter().filter(|c| c.parent == d.name
                        && c.typ == "part").count(),
                    if d.protected.is_empty() { String::new() }
                    else { format!(" · {}", d.protected) }))
                .collect();
            if !tables.is_empty() {
                let mut lines = vec!["Partitioning:".to_string()];
                lines.extend(tables);
                lines.push("  Creating or moving partitions is not \
                            offered here — use a dedicated tool \
                            (GNOME Disks/GParted) with the volume \
                            unmounted.".into());
                y = self.info_lines(ctx, x, y, &lines, m, t)
                    + m.spacing_sm;
            }
            if snap.storage_measuring {
                y = self.info_lines(ctx, x, y, &[
                    "Measuring folder usage… disks above are \
                     already current.".into(),
                ], m, t) + m.spacing_sm;
            }
            if !snap.udisks_present {
                y = self.info_lines(ctx, x, y, &[
                    "  Mount, unmount and eject need the system \
                     disk service (udisks2), which is not \
                     installed — those buttons are hidden.".into(),
                ], m, t) + m.spacing_sm;
            }
            y = self.info_lines(ctx, x, y, &[
                "Mount/unmount/eject use the system disk service. Format, \
                 label rename, filesystem check and grow ask for an \
                 explicit confirm, then administrator authentication. \
                 Nothing is ever formatted automatically.".into(),
                format!("TRIM (fstrim.timer): {}.", snap.trim_state),
            ], m, t) + m.section_gap;
            if snap.fstrim_present && (snap.trim_state == "enabled" || snap.trim_state == "disabled") {
                self.button(ctx, x, y, 170, "Run TRIM Now…", false,
                    "host:trim-run", m, t);
                y += pitch;
            }
        }
        // Home usage breakdown.
        if !snap.home_top.is_empty() {
            let mut lines = vec!["Home folder, largest first:".to_string()];
            for (name, n) in &snap.home_top {
                lines.push(format!("  {} — {}", name, fmt_bytes(*n)));
            }
            y = self.info_lines(ctx, x, y, &lines, m, t) + m.spacing_sm;
        }
        // Cleanup suggestions with real sizes.
        self.row_label(ctx, x, y, m, t, "Cleanup");
        y += m.sidebar_row_height;
        let fmt_opt = |v: Option<u64>| v.map(fmt_bytes)
            .unwrap_or_else(|| "size unknown".into());
        self.row_label_w(ctx, x, y, 250.0, m, t,
            &format!("Trash: {}", fmt_opt(snap.trash_sz)));
        self.button(ctx, x + 260, y, 140, "Empty Trash…", false,
            "host:trash-empty", m, t);
        y += pitch;
        self.row_label_w(ctx, x, y, 250.0, m, t,
            &format!("Cache (~/.cache): {}", fmt_opt(snap.cache_sz)));
        self.button(ctx, x + 260, y, 150, "Open Cache Folder", false,
            "host:open-cache", m, t);
        y += pitch;
        y = self.info_lines(ctx, x, y, &[
            format!("  Downloads: {} · Package cache: {}",
                fmt_opt(snap.downloads_sz), fmt_opt(snap.apt_sz)),
            "Empty Trash empties the XDG Trash after a confirm. Cache \
             is opened, not deleted — apps own their cache contents. \
             The package cache is cleaned by your package manager \
             (apt clean), not from here.".into(),
        ], m, t);
        let _ = y;
    }

    /// Selected disk/partition detail (v0.0.231).
    fn storage_detail(&mut self, ctx: &cairo::Context, x: i32, mut y: i32,
                      cw: i32, d: &DiskRow, snap: &HostSnap,
                      m: &markhor_theme::Metrics, t: &Theme) -> i32 {
        let pitch = m.form_row_height;
        let dev = format!("/dev/{}", d.name);
        let mut lines: Vec<String> = Vec::new();
        let mut head = disk_friendly_label(d);
        if d.typ == "disk" {
            let kind = match d.rota {
                Some(false) => "SSD / flash",
                Some(true) => "spinning disk",
                None => "",
            };
            if !kind.is_empty() {
                head = format!("{} · {}", head, kind);
            }
            if d.removable {
                head = format!("{} · removable", head);
            }
        }
        lines.push(head);
        if !d.protected.is_empty() {
            lines.push(format!("  Protected: {}. Format, unmount \
                                and power off are not offered for \
                                it.", d.protected));
        }
        if !d.pttype.is_empty() {
            lines.push(format!("  Partition table: {}",
                d.pttype.to_uppercase()));
        }
        lines.push(format!("  Device: /dev/{}", d.name));
        if !d.model.trim().is_empty() && d.typ != "disk" {
            lines.push(format!("  Model: {}", d.model.trim()));
        }
        if !d.vendor.trim().is_empty()
            && !d.vendor.starts_with("0x")
        {
            lines.push(format!("  Vendor: {}", d.vendor.trim()));
        }
        if !d.serial.trim().is_empty() {
            lines.push(format!("  Serial: {}", d.serial.trim()));
        }
        if !d.tran.trim().is_empty() {
            lines.push(format!("  Interface: {}",
                d.tran.trim().to_uppercase()));
        }
        if !d.fstype.is_empty() {
            lines.push(format!("  Filesystem: {} ({})",
                markhor_core::names::fstype_friendly(&d.fstype), d.fstype));
        }
        if !d.label.trim().is_empty() {
            lines.push(format!("  Label: {}", d.label.trim()));
        }
        if !d.uuid.trim().is_empty() {
            lines.push(format!("  UUID: {}", d.uuid.trim()));
        }
        if d.fsused > 0 || d.fsavail > 0 {
            lines.push(format!("  Used {} · free {}",
                fmt_bytes(d.fsused), fmt_bytes(d.fsavail)));
        }
        if !d.mount.is_empty() && d.mount != "[SWAP]" {
            lines.push(format!("  Mounted at {}", d.mount));
            if let Some(opts) = snap.mount_opts.get(&d.mount) {
                lines.push(format!("  Mount options: {}", opts));
            }
        }
        if d.typ == "disk" {
            if let Some(smart) = snap.smart.get(&dev) {
                lines.push(format!("  {}", smart));
            }
        }
        if d.fstype == "crypto_LUKS" {
            lines.push("  Encrypted volume (LUKS). Unlocking asks for \
                        its passphrase, which goes only to the disk \
                        service — never logged.".into());
        }
        y = self.grouped_info_lines(ctx, x, cw, y, &lines, m, t)
            + m.spacing_sm;
        // Actions.
        let mut bx = x;
        let mut by = y;
        let mut place = |this: &mut Self, w: i32, text: &str,
                         action: String| {
            let w = w.max(markhor_render::text_size(ctx, &m.font_family,
                m.font_size, markhor_render::Weight::Normal, text).0 as i32
                + 24);
            if bx + w > x + cw && bx > x {
                bx = x;
                by += pitch;
            }
            this.button(ctx, bx, by, w, text, false, &action, m, t);
            bx += w + m.spacing_xs;
        };
        if !d.fstype.is_empty() && d.fstype != "crypto_LUKS"
            && d.fstype != "swap"
        {
            place(self, 150, "Check Filesystem…",
                format!("host:disk-check:{}", dev));
            place(self, 170, "Grow to Fill Partition…",
                format!("host:disk-grow:{}", dev));
        }
        // S14-269: no Power Off for internal/system
        // disks, ever; removable unprotected disks get
        // Eject on their row.
        if d.fstype == "crypto_LUKS" && snap.udisks_present
            && luks_lock_refusal(&snap.disks, d).is_none()
        {
            place(self, 130, "Lock Volume…",
                format!("host:luks-lock:{}", dev));
        }
        y = by + pitch;
        // Label rename (filesystem volumes only).
        if !d.fstype.is_empty() && d.fstype != "crypto_LUKS"
            && d.fstype != "swap"
        {
            self.row_label_w(ctx, x, y, 130.0, m, t, "Rename label");
            self.host_field(ctx, x + 140, y, 190, "disk-label",
                "New label", false, m, t);
            self.button(ctx, x + 140 + 190 + m.spacing_xs, y, 110,
                "Rename…", false, "host:disk-label-apply", m, t);
            y += pitch;
        }
        // LUKS unlock passphrase.
        if d.fstype == "crypto_LUKS" {
            self.row_label_w(ctx, x, y, 130.0, m, t, "Passphrase");
            self.host_field(ctx, x + 140, y, 190, "luks-pw",
                "LUKS passphrase", true, m, t);
            self.button(ctx, x + 140 + 190 + m.spacing_xs, y, 110,
                "Unlock", false, "host:luks-unlock", m, t);
            y += pitch;
        }
        y = self.info_lines(ctx, x, y, &[
            "Resize guidance: Grow extends the filesystem to fill its \
             partition (safe direction only). Moving or shrinking \
             partitions needs a dedicated tool (GNOME Disks/GParted) \
             with the volume unmounted — Settings never shrinks.".into(),
        ], m, t) + m.spacing_sm;
        y
    }

    fn page_users(&mut self, ctx: &cairo::Context, x: i32, cw: i32,
                  m: &markhor_theme::Metrics, t: &Theme) {
        // v0.0.232 depth: avatar via open panel, full-name
        // edit, account-type modal, autologin/guest state,
        // delete confirm. HostSnap only; passwords only via
        // the passwd terminal flow.
        let pitch = m.form_row_height;
        let mut y = page_top(m)
            + self.confirm_row(ctx, x, page_top(m), cw, m, t);
        let Some(snap) = self.snap_for("users") else {
            self.info_lines(ctx, x, y, &["Reading users…".into()], m, t);
            return;
        };
        let cur_user = std::env::var("USER").unwrap_or_else(|_| "unknown".into());
        if self.user_sel.is_empty() {
            self.user_sel = cur_user.clone();
            if self.full_name.is_empty() {
                if let Some(u) = snap.users.iter()
                    .find(|u| u.name == cur_user)
                {
                    self.full_name = u.gecos.trim().to_string();
                    self.full_name_c = self.full_name.len();
                }
            }
        }
        let cur_row = snap.users.iter().find(|u| u.name == cur_user);
        let cur_full = cur_row
            .map(|u| u.gecos.trim().to_string())
            .filter(|g| !g.is_empty())
            .unwrap_or_else(|| cur_user.clone());
        // Current user card: avatar image (~/.face) or initials.
        let home = std::env::var("HOME").unwrap_or_default();
        let face = std::path::PathBuf::from(&home).join(".face");
        let avatar = if face.is_file() {
            markhor_render::load_image_surface(&face)
        } else { None };
        match avatar {
            Some(surf) => {
                ctx.save().unwrap();
                ctx.arc(x as f64 + 24.0, y as f64 + 24.0, 24.0,
                    0.0, std::f64::consts::TAU);
                ctx.clip();
                let (iw, ih) = (surf.width() as f64, surf.height() as f64);
                let scale = (48.0 / iw.max(1.0)).max(48.0 / ih.max(1.0));
                ctx.translate(x as f64 + 24.0 - iw * scale / 2.0,
                              y as f64 + 24.0 - ih * scale / 2.0);
                ctx.scale(scale, scale);
                let _ = ctx.set_source_surface(&surf, 0.0, 0.0);
                let _ = ctx.paint();
                ctx.restore().unwrap();
            }
            None => {
                let initials: String = cur_full.split_whitespace()
                    .filter_map(|w| w.chars().next()).take(2)
                    .collect::<String>().to_uppercase();
                let (fill, ink) = t.colors.accent_pair();
                ctx.arc(x as f64 + 24.0, y as f64 + 24.0, 24.0,
                    0.0, std::f64::consts::TAU);
                markhor_render::set(ctx, fill);
                let _ = ctx.fill();
                markhor_render::draw_text_box_vcenter(ctx, x as f64, y as f64,
                    48.0, 48.0, &m.font_family, m.font_size,
                    markhor_render::Weight::Semibold, ink,
                    &initials, true);
            }
        }
        markhor_render::draw_text_box_vcenter(ctx, (x + 60) as f64, y as f64,
            (cw - 60).max(0) as f64, m.settings_control_height as f64,
            &m.font_family, m.heading_font_size,
            markhor_render::Weight::Semibold, t.colors.c(&t.colors.text),
            &cur_full, false);
        markhor_render::draw_text_box_vcenter(ctx, (x + 60) as f64,
            (y + m.settings_control_height) as f64, (cw - 60).max(0) as f64,
            m.settings_control_height as f64, &m.font_family,
            m.small_font_size, markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary),
            &format!("{}  •  {}  •  {}",
                if snap.admins.iter().any(|a| a == &cur_user) {
                    "Administrator"
                } else { "Standard" },
                cur_user, home), false);
        y += (2 * m.settings_control_height + m.spacing_sm).max(56);
        let change_w = markhor_appkit::button_width(ctx,
            "Change Picture…", m).max(150);
        self.button(ctx, x, y, change_w, "Change Picture…", false,
            "host:user-avatar", m, t);
        if face.is_file() {
            let remove_w = markhor_appkit::button_width(ctx,
                "Remove Picture", m).max(130);
            self.button(ctx, x + change_w + m.spacing_sm, y, remove_w,
                "Remove Picture", false, "host:user-avatar-remove", m, t);
        }
        y += pitch + m.spacing_sm;
        // Account list: select a user to edit below.
        if snap.users.is_empty() {
            y = self.info_lines(ctx, x, y, &[
                "No regular user accounts found.".into(),
            ], m, t) + m.section_gap;
        }
        for u in snap.users.iter() { // page scrolls; no silent cap
            let shell = markhor_core::names::shell_friendly(&u.shell);
            let label = format!("{}{}",
                user_friendly_label(u, &snap.admins, &cur_user),
                if shell.is_empty() { String::new() }
                else { format!("  ·  {}", shell) });
            let pw_w = markhor_appkit::button_width(ctx, "Password…", m)
                .max(110);
            let rm_w = if u.name != cur_user {
                markhor_appkit::button_width(ctx, "Remove…", m).max(90)
            } else { 0 };
            let label_need = markhor_render::text_size(ctx, &m.font_family,
                m.font_size, markhor_render::Weight::Normal, &label)
                .0.ceil() as i32 + 2 * m.spacing_sm;
            let actions = pw_w + rm_w + 2 * m.spacing_sm;
            if label_need + actions <= cw {
                let bw = label_need.max(180).min(cw - actions);
                self.button(ctx, x, y, bw, &label,
                    self.user_sel == u.name,
                    &format!("host:user-sel:{}", u.name), m, t);
                self.button(ctx, x + bw + m.spacing_sm, y, pw_w,
                    "Password…", false,
                    &format!("host:user-passwd:{}", u.name), m, t);
                if u.name != cur_user {
                    self.button(ctx, x + bw + pw_w + 2 * m.spacing_sm,
                        y, rm_w, "Remove…", false,
                        &format!("host:user-remove:{}", u.name), m, t);
                }
                y += pitch;
            } else {
                // Large text: name whole on its own row,
                // actions below (was "Alex Demo - A...").
                self.button(ctx, x, y, label_need.min(cw), &label,
                    self.user_sel == u.name,
                    &format!("host:user-sel:{}", u.name), m, t);
                y += pitch;
                let pw = format!("host:user-passwd:{}", u.name);
                let rm = format!("host:user-remove:{}", u.name);
                let mut items = vec![("Password…", pw.as_str(), false)];
                if u.name != cur_user {
                    items.push(("Remove…", rm.as_str(), false));
                }
                y = self.button_flow(ctx, x, y, cw, &items, m, t);
            }
        }
        // Selected-user detail.
        let sel = snap.users.iter()
            .find(|u| u.name == self.user_sel).cloned();
        if let Some(u) = sel {
            y += m.spacing_sm;
            self.row_label(ctx, x, y, m, t,
                &format!("{} ({})", if u.gecos.trim().is_empty() {
                    u.name.clone()
                } else { u.gecos.trim().to_string() }, u.name));
            y += m.sidebar_row_height;
            let fw = (cw - 130).clamp(140, 320);
            self.host_field(ctx, x, y, fw, "full-name",
                "Full name", false, m, t);
            self.button(ctx, x + fw + m.spacing_sm, y, 110,
                "Apply", false, "host:user-fullname", m, t);
            y += pitch;
            let is_admin = snap.admins.iter().any(|a| a == &u.name);
            let type_label = format!("{} — change",
                if is_admin { "Administrator" } else { "Standard" });
            y += self.change_row(ctx, x, y, cw, "Account type",
                &type_label,
                &format!("modal:user-type:{}", u.name), 200, m, t);
            y = self.info_lines(ctx, x, y, &[
                format!("  Home: {} · Shell: {}", u.home,
                    if u.shell.is_empty() { "—".into() }
                    else { markhor_core::names::shell_friendly(&u.shell) }),
            ], m, t) + m.spacing_sm;
        }
        // Autologin + guest.
        y += m.spacing_sm;
        if snap.autologin_supported {
            let auto_on = snap.autologin_user == cur_user;
            y += pitch + self.switch_row(ctx, x, y,
                &format!("Log in automatically as {}", cur_user),
                auto_on, "host:autologin-toggle", m, t);
            if !snap.autologin_user.is_empty() && !auto_on {
                y = self.info_lines(ctx, x, y, &[
                    format!("  Automatic login is currently set for {}.",
                        snap.autologin_user),
                ], m, t) + m.spacing_sm;
            }
            y += pitch + self.switch_row(ctx, x, y, "Allow guest session",
                snap.guest_on.unwrap_or(true), "host:guest-toggle", m, t);
            y = self.info_lines(ctx, x, y, &[
                "  Written to the LightDM configuration (administrator \
                 authentication); applies at next boot/login screen.".into(),
            ], m, t) + m.spacing_sm;
        } else {
            y = self.info_lines(ctx, x, y, &[
                format!("Automatic login: {} (display manager: {}).",
                    if snap.autologin_user.is_empty() {
                        "off".to_string()
                    } else {
                        format!("on for {}", snap.autologin_user)
                    }, snap.dm_name),
                "  Changing it here is supported for LightDM only — \
                 this machine's display manager is not edited by \
                 Settings rather than guessed at.".into(),
                "  Guest session state is managed by the display \
                 manager on this machine.".into(),
            ], m, t) + m.spacing_sm;
        }
        // Add user.
        self.row_label(ctx, x, y, m, t, "Add user");
        y += m.sidebar_row_height;
        let fw = (cw - 130).clamp(140, 300);
        self.host_field(ctx, x, y, fw, "new-user", "New user name",
            false, m, t);
        self.button(ctx, x + fw + m.spacing_sm, y, 110, "Add…", true,
            "host:user-add", m, t);
        y += pitch;
        self.info_lines(ctx, x, y, &[
            "Changing your own password asks for your current password \
             in a terminal — no administrator prompt. Adding/removing \
             users, account type and another user's password need \
             administrator authentication. Settings never asks for or \
             sets passwords itself; system accounts are not listed.".into(),
        ], m, t);
    }


    fn page_datetime(&mut self, ctx: &cairo::Context, x: i32, cw: i32,
                     m: &markhor_theme::Metrics, t: &Theme) {
        // v0.0.232: calendar + time picker replacing the
        // text field; auto-timezone honest; 24h wired to
        // the panel clock token. HostSnap only.
        let pitch = m.form_row_height;
        let mut y = page_top(m);
        let Some(snap) = self.snap_for("date-time") else {
            self.info_lines(ctx, x, y, &["Reading date & time…".into()],
                m, t);
            return;
        };
        if self.dt_sel.is_none() {
            self.dt_sel = snap.dt_parts;
        }
        // S14-238: Now is now — one date read per
        // second, not the 15s snapshot's.
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs()).unwrap_or(0);
        if self.dt_now_cache.0 != secs {
            self.dt_now_cache = (secs,
                run_cmd("date", &["+%A %d %B %Y, %H:%M:%S"])
                    .unwrap_or_else(|_| snap.dt_now.clone()));
        }
        y = self.info_lines(ctx, x, y, &[
            format!("Now: {}", self.dt_now_cache.1),
            format!("  Time zone: {}",
                markhor_core::names::timezone_friendly(&snap.dt_tz)),
        ], m, t) + m.section_gap;
        let label = format!("{} — change",
            markhor_core::names::timezone_friendly(&snap.dt_tz));
        y += self.change_row(ctx, x, y, cw, "Time zone", &label,
            "modal:timezone", 180, m, t);
        match snap.dt_ntp {
            Some(on) => {
                y += pitch + self.switch_row(ctx, x, y, "Automatic time (NTP)", on,
                    "host:ntp-toggle", m, t);
            }
            None => {
                y = self.info_lines(ctx, x, y, &[
                    "Automatic time is not available on this machine — its \
                     state cannot be read or changed here.".into(),
                ], m, t) + m.spacing_sm;
            }
        }
        y = self.info_lines(ctx, x, y, &[
            if snap.geoclue_present {
                "Automatic time zone: location service (GeoClue) is \
                 present, but Markhor does not read your location — set \
                 the time zone above.".to_string()
            } else {
                "Automatic time zone is not available (no GeoClue \
                 location service on this machine) — set the time \
                 zone above.".to_string()
            },
        ], m, t) + m.section_gap;
        // Calendar picker.
        let (yy, mo, dd, hh, mi) = self.dt_sel
            .unwrap_or((2026, 1, 1, 12, 0));
        self.row_label(ctx, x, y, m, t, "Set date and time manually");
        y += m.sidebar_row_height;
        self.button(ctx, x, y, 40, "‹", false, "host:dt-month:-", m, t);
        markhor_render::draw_text_box_vcenter(ctx, (x + 48) as f64, y as f64,
            200.0, m.settings_control_height as f64, &m.font_family,
            m.font_size, markhor_render::Weight::Semibold,
            t.colors.c(&t.colors.text),
            &format!("{} {}", month_name(mo), yy), true);
        self.button(ctx, x + 256, y, 40, "›", false,
            "host:dt-month:+", m, t);
        y += pitch;
        let cell = 44;
        for (i, wd) in ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"]
            .iter().enumerate()
        {
            markhor_render::draw_text_box_vcenter(ctx,
                (x + i as i32 * cell) as f64, y as f64, cell as f64,
                m.settings_control_height as f64, &m.font_family,
                m.small_font_size, markhor_render::Weight::Semibold,
                t.colors.c(&t.colors.text_secondary), wd, true);
        }
        y += m.sidebar_row_height;
        let first = weekday_mon0(yy, mo, 1) as i32;
        let days = days_in_month(yy, mo) as i32;
        let rows = (first + days + 6) / 7;
        for d in 1..=days {
            let idx = first + d - 1;
            let (col, row) = (idx % 7, idx / 7);
            self.button(ctx, x + col * cell, y + row * 36, cell - 4,
                &d.to_string(), d as u32 == dd,
                &format!("host:dt-day:{}", d), m, t);
        }
        y += rows * 36 + m.spacing_sm;
        // Time steppers.
        self.row_label(ctx, x, y, m, t, "Time");
        let tx = x + 80;
        self.button(ctx, tx, y, 30, "−", false, "host:dt-hour:-", m, t);
        markhor_render::draw_text_box_vcenter(ctx, (tx + 38) as f64, y as f64,
            44.0, m.settings_control_height as f64, &m.font_family,
            m.font_size, markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text), &format!("{:02}", hh), true);
        self.button(ctx, tx + 90, y, 30, "+", false,
            "host:dt-hour:+", m, t);
        markhor_render::draw_text_box_vcenter(ctx, (tx + 128) as f64, y as f64,
            16.0, m.settings_control_height as f64, &m.font_family,
            m.font_size, markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text), ":", true);
        self.button(ctx, tx + 152, y, 30, "−", false,
            "host:dt-min:-", m, t);
        markhor_render::draw_text_box_vcenter(ctx, (tx + 190) as f64, y as f64,
            44.0, m.settings_control_height as f64, &m.font_family,
            m.font_size, markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text), &format!("{:02}", mi), true);
        self.button(ctx, tx + 242, y, 30, "+", false,
            "host:dt-min:+", m, t);
        self.button(ctx, tx + 284, y, 90, "Now", false,
            "host:dt-now", m, t);
        y += pitch;
        self.button(ctx, x, y, 230, "Set Date & Time…", true,
            "host:set-time-picker", m, t);
        y += pitch;
        y = self.info_lines(ctx, x, y, &[
            format!("  Selected: {} {} {}, {:02}:{:02}. Manual time needs \
                     automatic time off first and administrator \
                     authentication.",
                dd, month_name(mo), yy, hh, mi),
        ], m, t) + m.section_gap;
        let pv = markhor_core::read_toml_json(&markhor_core::config_file("panel.toml"));
        let is24 = pv.get("clock_24h").and_then(|v| v.as_bool())
            .unwrap_or(true);
        let secs = pv.get("clock_seconds").and_then(|v| v.as_bool())
            .unwrap_or(false);
        self.row_label(ctx, x, y, m, t, "Menu-bar clock format");
        self.button(ctx, x + 260, y, 90, "24-hour", is24,
            "panelclock:24", m, t);
        self.button(ctx, x + 358, y, 90, "12-hour", !is24,
            "panelclock:12", m, t);
        y += pitch;
        self.switch_row(ctx, x, y, "Show seconds", secs,
            "panelitem:clock_seconds", m, t);
        y += pitch;
        self.info_lines(ctx, x, y, &[
            "This format is every clock's: menu bar, lock screen, \
             screen saver, desktop widgets and Clock. Changing \
             the time zone, automatic time or the clock needs \
             administrator authentication.".into(),
        ], m, t);
    }


    fn page_language(&mut self, ctx: &cairo::Context, x: i32, cw: i32,
                     m: &markhor_theme::Metrics, t: &Theme) {
        let pitch = m.form_row_height;
        let mut y = page_top(m);
        let lang = std::env::var("LANG").unwrap_or_else(|_| "unset".into());
        let saved = markhor_core::read_toml_json(&markhor_core::config_file("language.toml"))
            .get("locale").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let current = if saved.is_empty() { lang.clone() } else { saved.clone() };
        y = self.info_lines(ctx, x, y, &[
            format!("Session language: {}",
                markhor_core::names::locale_friendly(&lang)),
            if saved.is_empty() {
                "  No saved Markhor language yet.".to_string()
            } else {
                format!("  Saved for next login: {}",
                    markhor_core::names::locale_friendly(&saved))
            },
        ], m, t) + m.section_gap;
        let label = format!("{} — change",
            markhor_core::names::locale_friendly(&current));
        y += self.change_row(ctx, x, y, cw, "Language & region",
            &label, "modal:locale", 180, m, t);
        // Region format preview for the current locale.
        let sample = self.locale_sample(&current);
        y = self.info_lines(ctx, x, y, &[
            format!("Preview ({}):", markhor_core::names::locale_friendly(&current)),
            format!("  {}", sample),
        ], m, t) + m.section_gap;
        self.button(ctx, x, y, 200, "Keyboard…", false, "page:keyboard", m, t);
        y += pitch;
        self.info_lines(ctx, x, y, &[
            "Choosing a language saves it for your next login. The \
             running session's language does not change mid-flight. \
             Dates and numbers in applications follow it; Markhor's \
             own interface text is English for now, and only \
             languages already generated on this machine can be \
             chosen (generate more with your system tools).".into(),
        ], m, t);
    }

    /// Date/number sample in a locale, cached.
    fn locale_sample(&mut self, locale: &str) -> String {
        let key = format!("locale:{}", locale);
        if let Some(v) = self.sample_cache.get(&key) { return v.clone(); }
        let date = std::process::Command::new("date")
            .arg("+%A %d %B %Y").env("LC_ALL", locale).output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        let num = std::process::Command::new("printf")
            .arg("%'.2f").arg("1234567.89").env("LC_ALL", locale).output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        let v = format!("{}  •  {}", date, num);
        self.sample_cache.insert(key, v.clone());
        v
    }

    fn page_printers(&mut self, ctx: &cairo::Context, x: i32, cw: i32,
                     m: &markhor_theme::Metrics, t: &Theme) {
        // v0.0.232 depth: scanners, job queue + cancel,
        // test page, remove, lpadmin add flow. HostSnap only.
        let pitch = m.form_row_height;
        let mut y = page_top(m)
            + self.confirm_row(ctx, x, page_top(m), cw, m, t);
        let Some(snap) = self.snap_for("printers") else {
            self.info_lines(ctx, x, y, &["Reading printers…".into()],
                m, t);
            return;
        };
        let desc_of = |q: &str| snap.printer_desc.iter()
            .find(|(name, _, _)| name == q)
            .map(|(_, d, _)| d.clone()).unwrap_or_default();
        if !snap.cups_present {
            y = self.info_lines(ctx, x, y, &[
                "No print service on this machine.".into(),
                "  Install CUPS to add printers — nothing to configure here yet.".into(),
            ], m, t) + m.section_gap;
        } else if !snap.cups_error.is_empty() {
            y = self.info_lines(ctx, x, y, &[
                "Print service is installed but not running.".into(),
                "  Start CUPS (systemctl start cups) to see printers \
                 and jobs — nothing is listed while it is down.".into(),
            ], m, t) + m.section_gap;
        } else if snap.printers.is_empty() {
            y = self.info_lines(ctx, x, y, &[
                "Print service is running; no printers configured.".into(),
            ], m, t) + m.section_gap;
        } else {
            for p in &snap.printers {
                let is_def = snap.printer_default.as_deref()
                    == Some(p.as_str());
                self.row_label_w(ctx, x, y, cw as f64, m, t,
                    &format!("{}{}", if is_def { "● " } else { "" },
                        printer_friendly(p, &desc_of(p))));
                y += m.sidebar_row_height;
                let a1 = format!("host:printer-default:{}", p);
                let a2 = format!("host:printer-test:{}", p);
                let a3 = format!("host:printer-remove:{}", p);
                let mut items: Vec<(&str, &str, bool)> = Vec::new();
                if !is_def { items.push(("Make Default", &a1, false)); }
                items.push(("Test Page", &a2, false));
                items.push(("Remove…", &a3, false));
                y = self.button_flow(ctx, x, y, cw, &items, m, t);
            }
            let label = format!("{} — change",
                snap.printer_default.as_deref()
                    .map(|d| printer_friendly(d, &desc_of(d)))
                    .unwrap_or_else(|| "None".into()));
            y += self.change_row(ctx, x, y, cw, "Default printer",
                &label, "modal:printer", 220, m, t);
            y += m.spacing_sm;
        }
        // Job queue.
        self.row_label(ctx, x, y, m, t, "Print queue");
        y += m.sidebar_row_height;
        if !snap.cups_present || !snap.cups_error.is_empty() {
            y = self.info_lines(ctx, x, y, &[
                "  Queue unavailable without a running print service.".into(),
            ], m, t) + m.spacing_sm;
        } else if snap.print_jobs.is_empty() {
            y = self.info_lines(ctx, x, y, &[
                "  No jobs waiting.".into(),
            ], m, t) + m.spacing_sm;
        } else {
            for job in snap.print_jobs.iter().take(10) {
                let bw = (cw - 130).clamp(160, 400);
                self.row_label_w(ctx, x, y, bw as f64, m, t,
                    &format!("{} · {} · {} bytes",
                        job.id, job.user, job.size));
                self.button(ctx, x + bw + m.spacing_sm, y, 110,
                    "Cancel Job", false,
                    &format!("host:job-cancel:{}", job.id), m, t);
                y += pitch;
            }
            if snap.print_jobs.len() > 10 {
                y = self.info_lines(ctx, x, y, &[
                    format!("  …and {} more jobs.",
                        snap.print_jobs.len() - 10),
                ], m, t) + m.spacing_sm;
            }
        }
        y += m.spacing_sm;
        // Scanners.
        self.row_label(ctx, x, y, m, t, "Scanners");
        y += m.sidebar_row_height;
        if !snap.scanimage_present {
            y = self.info_lines(ctx, x, y, &[
                "  Scanner support is not installed (scanimage/SANE) — \
                 scanners cannot be listed here.".into(),
            ], m, t) + m.spacing_sm;
        } else if snap.scanners.is_empty() {
            y = self.info_lines(ctx, x, y, &[
                "  No scanners found (scanimage reported none — check \
                 the scanner is on and connected).".into(),
            ], m, t) + m.spacing_sm;
        } else {
            let lines: Vec<String> = snap.scanners.iter()
                .map(|s| format!("● {}", s)).collect();
            y = self.info_lines(ctx, x, y, &lines, m, t) + m.spacing_sm;
        }
        y += m.spacing_sm;
        // Add printer.
        self.row_label(ctx, x, y, m, t, "Add printer");
        y += m.sidebar_row_height;
        if snap.lpadmin_present {
            let fw = (cw - 130).clamp(140, 300);
            self.host_field(ctx, x, y, fw, "printer-name",
                "Printer name (e.g. Office)", false, m, t);
            y += pitch;
            self.host_field(ctx, x, y, fw, "printer-uri",
                "Address (ipp://host/ipp/print or socket://host)",
                false, m, t);
            self.button(ctx, x + fw + m.spacing_sm, y, 110, "Add…",
                true, "host:printer-add-lpadmin", m, t);
            y += pitch;
            y = self.info_lines(ctx, x, y, &[
                "  Adds a driverless (IPP Everywhere) queue with lpadmin; \
                 administrator authentication may be asked. USB printers \
                 usually appear with a usb:// address in the CUPS web \
                 interface at localhost:631.".into(),
            ], m, t) + m.spacing_sm;
        } else {
            y = self.info_lines(ctx, x, y, &[
                "  Adding a printer needs CUPS tools (lpadmin, not \
                 installed) or the CUPS web interface at localhost:631 — \
                 Settings does not fake an add flow.".into(),
            ], m, t) + m.spacing_sm;
        }
        // v0.0.233: no system-config-printer (GTK)
        // hand-off — adding is the lpadmin flow above.
        self.info_lines(ctx, x, y, &[
            "The default printer is per-user — no administrator \
             authentication needed. Removing a printer or adding one \
             may ask for it.".into(),
        ], m, t);
    }


    // ---- v0.0.212 selection modal ----
    fn modal_log(&self, line: String) {
        println!("{}", line);
        markhor_core::log("markhor-settings", &line);
    }

    fn modal_geom(&self, modal: &SelectionModal) -> ModalGeom {
        modal_geometry(self.w, self.h, &self.theme.metrics,
                       modal_has_search(modal.options.len()),
                       false)
    }

    /// Open the modal for a kind, highlighting the
    /// preselected value (Wallpaper page row) or the
    /// value live on disk. Building the option list
    /// reads the same sources the old controls read;
    /// nothing is written here.
    fn open_modal(&mut self, kind: ModalKind, preselect: Option<&str>, _focus_path: bool) {
        let t = self.theme.theme.clone();
        let m = self.theme.metrics.clone();
        let opt = |value: &str, label: &str, detail: &str, icon: &str| ModalOption {
            value: value.to_string(), label: label.to_string(),
            detail: detail.to_string(), icon: icon.to_string(),
        };
        let mode_options = |colour: bool| -> Vec<ModalOption> {
            vec![
                opt("light", "Light",
                    if colour { "Light colours everywhere." } else { "Light appearance everywhere." }, ""),
                opt("dark", "Dark",
                    if colour { "Dark colours everywhere." } else { "Dark appearance everywhere." }, ""),
                opt("high-contrast", "High Contrast",
                    "Maximum text/background contrast.", ""),
            ]
        };
        let (title, mut options, current): (String, Vec<ModalOption>, String) = match &kind {
            ModalKind::FontFamily => (
                "Font Family".into(),
                installed_font_families().iter()
                    .map(|f| opt(f, f, "", "")).collect(),
                m.font_family.clone(),
            ),
            ModalKind::IconTheme => (
                "Icon Theme".into(),
                installed_icon_themes(&t.icon_theme).iter()
                    .map(|(n, detail)| opt(n,
                        &markhor_core::names::theme_friendly(n),
                        &format!("{} ({})", detail, n), "")).collect(),
                t.icon_theme.clone(),
            ),
            ModalKind::ThemeMode => ("Appearance Mode".into(), mode_options(false), t.mode.clone()),
            ModalKind::ColourMode => ("Colour Mode".into(), mode_options(true), t.mode.clone()),
            ModalKind::CursorTheme => (
                "Cursor Theme".into(),
                installed_cursor_themes().iter()
                    .map(|n| opt(n, &markhor_core::names::theme_friendly(n),
                        n, "")).collect(),
                t.cursor_theme.clone(),
            ),
            ModalKind::DefaultApp(cat) => {
                let Some((_, label, mimes)) = DEFAULT_APP_CATEGORIES
                    .iter().find(|(c, _, _)| c == cat) else { return };
                let home = std::path::PathBuf::from(
                    std::env::var("HOME").unwrap_or_default());
                let path = markhor_core::apps::mimeapps_path_in(&home);
                let cur = markhor_core::apps::default_app_id_in(&path, mimes[0])
                    .map(|id| id.trim_end_matches(".desktop").to_string())
                    .unwrap_or_default();
                (format!("Default {}", label),
                 default_app_candidates(mimes).iter()
                     .map(|a| opt(&a.id, &a.name, &a.exec.join(" "), &a.icon))
                     .collect(),
                 cur)
            }
            ModalKind::MinimiseEffect => {
                let cur = markhor_core::read_toml_json(&markhor_core::config_file("dock.toml"))
                    .get("minimise_effect").and_then(|v| v.as_str())
                    .unwrap_or("scale").to_string();
                ("Minimise Effect".into(), vec![
                    opt("scale", "Scale", "The window shrinks straight down into its Dock icon.", ""),
                    opt("slide", "Slide", "The window slides down toward the Dock as it minimises.", ""),
                    opt("genie", "Magic Lamp", "The window pours into the Dock, magic-lamp-style.", ""),
                ], cur)
            }
            ModalKind::HotEdge(c) => {
                let (key, label) = match c.as_str() {
                    "tl" => ("top_left", "Top-left"),
                    "tr" => ("top_right", "Top-right"),
                    "bl" => ("bottom_left", "Bottom-left"),
                    _ => ("bottom_right", "Bottom-right"),
                };
                let cur = markhor_core::read_toml_json(&markhor_core::config_file("corners.toml"))
                    .get(key).and_then(|v| v.as_str())
                    .unwrap_or("none").to_string();
                (format!("Hot Edge — {}", label), vec![
                    opt("none", "Off", "This corner does nothing.", ""),
                    opt("mission-control", "Mission Deck", "Show every window and Place.", ""),
                    opt("launchpad", "Markpad", "Open the app launcher grid.", ""),
                    opt("notification-center", "Notice Center", "Open notifications and widgets.", ""),
                    opt("lock-screen", "Lock Screen", "Lock the session immediately.", ""),
                    opt("show-desktop", "Show Desktop", "Move windows aside to reveal the desktop.", ""),
                ], cur)
            }
            ModalKind::PerformanceMode => (
                "Performance Mode".into(), vec![
                    opt("auto", "Auto", "Full effects locally; over RDP or without a compositor, animation is capped at 30 fps to save bandwidth.", ""),
                    opt("full", "Full", "Always full effects: translucency, shadows and animation.", ""),
                    opt("reduced", "Reduced", "Caps animation at 30 fps everywhere. Durations stay as set above; turn on Reduce Motion for instant transitions.", ""),
                ], m.performance_mode.clone(),
            ),
            ModalKind::KeyboardLayout => {
                let (layouts, _) = xkb_layouts();
                let cur = markhor_core::read_toml_json(
                    &markhor_core::config_file("keyboard.toml"))
                    .get("layout").and_then(|v| v.as_str())
                    .unwrap_or("us").to_string();
                ("Keyboard Layout".into(),
                 layouts.iter().map(|(code, name)| opt(code,
                     name,
                     &format!("Layout code {} · Sample row: {}",
                         code, kb_sample_row(code)), ""))
                     .collect(),
                 cur)
            }
            ModalKind::KeyboardVariant(layout) => {
                let (_, variants) = xkb_layouts();
                let cur = markhor_core::read_toml_json(
                    &markhor_core::config_file("keyboard.toml"))
                    .get("variant").and_then(|v| v.as_str())
                    .unwrap_or("").to_string();
                let mut opts = vec![opt("", "Default variant",
                    "The layout's standard key map.", "")];
                opts.extend(variants.iter()
                    .filter(|(_, l, _)| l == layout)
                    .map(|(var, _, name)| opt(var, name,
                        &format!("Variant code {} · {}",
                            var, layout_friendly(layout)), "")));
                (format!("Variant — {}", layout_friendly(layout)), opts, cur)
            }
            ModalKind::SoundSink => {
                let snap = self.snap_for("sound");
                let sinks = snap.map(|s| s.sinks).unwrap_or_default();
                let cur = sinks.iter().find(|d| d.is_default)
                    .map(|d| d.name.clone()).unwrap_or_default();
                ("Output Device".into(),
                 sinks.iter().map(|d| opt(&d.name, &d.desc,
                     &format!("Output device · {}", d.name), ""))
                     .collect(),
                 cur)
            }
            ModalKind::SoundSource => {
                let snap = self.snap_for("sound");
                let sources = snap.map(|s| s.sources).unwrap_or_default();
                let cur = sources.iter().find(|d| d.is_default)
                    .map(|d| d.name.clone()).unwrap_or_default();
                ("Input Device".into(),
                 sources.iter().map(|d| opt(&d.name, &d.desc,
                     &format!("Input device · {}", d.name), ""))
                     .collect(),
                 cur)
            }
            ModalKind::SoundPort(out) => {
                let snap = self.snap_for("sound");
                let devs = snap.map(|s| if *out { s.sinks }
                    else { s.sources }).unwrap_or_default();
                let dev = devs.iter().find(|d| d.is_default);
                let cur = dev.map(|d| d.active_port.clone())
                    .unwrap_or_default();
                (if *out { "Output Port".into() }
                 else { "Input Port".into() },
                 dev.map(|d| d.ports.iter().map(|(id, desc, avail)|
                     opt(id, desc,
                         if *avail { "Available on this device." }
                         else { "Not currently available (nothing plugged in)." },
                         "")).collect())
                     .unwrap_or_default(),
                 cur)
            }
            ModalKind::AlertSound => {
                let snap = self.snap_for("sound");
                let sounds = snap.map(|s| s.alert_sounds)
                    .unwrap_or_default();
                let cur = markhor_core::read_toml_json(
                    &markhor_core::config_file("sound.toml"))
                    .get("alert_sound").and_then(|v| v.as_str())
                    .unwrap_or("").to_string();
                let mut opts = vec![opt("", "System default",
                    "No Markhor alert sound; the system bell only.", "")];
                opts.extend(sounds.iter().map(|name| {
                    let stem = name.trim_end_matches(".oga")
                        .trim_end_matches(".ogg")
                        .trim_end_matches(".wav");
                    opt(name,
                        &markhor_core::names::prettify_name(stem),
                        &format!("System sound {}", name), "")
                }));
                ("Alert Sound".into(), opts, cur)
            }
            ModalKind::DisplayMode(output) => {
                let snap = self.snap_for("displays");
                let out = snap.and_then(|s| s.outputs.into_iter()
                    .find(|o| &o.name == output));
                let (modes, current) = match &out {
                    Some(o) => {
                        let cur = if o.current.is_empty() {
                            String::new()
                        } else {
                            format!("{}@{}",
                                o.current,
                                o.current_hz.map(|hz|
                                    format!("{:.0}", hz))
                                    .unwrap_or_default())
                        };
                        (o.modes.clone(), cur)
                    }
                    None => (Vec::new(), String::new()),
                };
                (format!("Resolution — {}", output),
                 modes.iter().flat_map(|(mode, rates)| {
                     let (w, h) = mode.split_once('x')
                         .map(|(a, b)| (a.parse::<f64>().unwrap_or(0.0),
                                        b.parse::<f64>().unwrap_or(0.0)))
                         .unwrap_or((0.0, 0.0));
                     let rates = if rates.is_empty() {
                         vec![0.0]
                     } else {
                         rates.clone()
                     };
                     rates.into_iter().map(move |hz| {
                         let value = if hz > 0.0 {
                             format!("{}@{:.0}", mode, hz)
                         } else {
                             mode.clone()
                         };
                         opt(&value,
                             &markhor_core::names::resolution_friendly(
                                 mode,
                                 if hz > 0.0 { Some(hz) } else { None }),
                             &format!("{:.2} megapixels, aspect {:.2}. Applies at once; confirm within 15s or it reverts.",
                                 w * h / 1_000_000.0,
                                 if h > 0.0 { w / h } else { 0.0 }), "")
                     }).collect::<Vec<_>>()
                 }).collect(),
                 current)
            }
            ModalKind::DisplayRotation(output) => {
                let snap = self.snap_for("displays");
                let cur = snap.and_then(|s| s.outputs.into_iter()
                    .find(|o| &o.name == output))
                    .map(|o| o.rotation)
                    .unwrap_or_else(|| "normal".into());
                (format!("Rotation — {}", output),
                 vec![
                     opt("normal", "Normal",
                         "Standard landscape orientation.", ""),
                     opt("left", "Rotated left (portrait)",
                         "Turns the picture 90° left.", ""),
                     opt("right", "Rotated right (portrait)",
                         "Turns the picture 90° right.", ""),
                     opt("inverted", "Upside down",
                         "Turns the picture 180°.", ""),
                 ], cur)
            }
            ModalKind::DisplayArrange(output) => {
                let snap = self.snap_for("displays");
                let outputs = snap.map(|s| s.outputs)
                    .unwrap_or_default();
                let other = outputs.iter()
                    .find(|o| o.connected && &o.name != output)
                    .map(|o| o.name.clone()).unwrap_or_default();
                let other_friendly = display_friendly(&other);
                (format!("Arrange — {}", output),
                 vec![
                     opt("mirror", "Mirror (same picture)",
                         &format!("Show the same picture as {}.",
                             other_friendly), ""),
                     opt("right-of", "Extend to the right",
                         &format!("Place this display right of {}.",
                             other_friendly), ""),
                     opt("left-of", "Extend to the left",
                         &format!("Place this display left of {}.",
                             other_friendly), ""),
                     opt("above", "Extend above",
                         &format!("Place this display above {}.",
                             other_friendly), ""),
                     opt("below", "Extend below",
                         &format!("Place this display below {}.",
                             other_friendly), ""),
                 ], String::new())
            }
            ModalKind::Timezone => {
                // S14-239: timezone_friendly spawns one
                // `date` per zone for its offset — 484
                // spawns froze the UI for seconds. Labels
                // come from zone.tab alone; the preview
                // shows the selected zone's time/offset
                // with one cached spawn.
                let cur = system_timezone();
                let tab: std::collections::HashMap<String, String> =
                    std::fs::read_to_string("/usr/share/zoneinfo/zone.tab")
                        .unwrap_or_default().lines()
                        .filter(|l| !l.starts_with('#'))
                        .filter_map(|l| {
                            let f: Vec<&str> = l.split('\t').collect();
                            if f.len() >= 3 {
                                Some((f[2].to_string(), f[0].to_string()))
                            } else { None }
                        }).collect();
                ("Time Zone".into(),
                 list_zones().iter().map(|z| opt(z,
                     &markhor_core::names::timezone_friendly_with(
                         z, tab.get(z).map(|c| c.as_str()), None),
                     "Administrator authentication is asked.", ""))
                     .collect(),
                 cur)
            }
            ModalKind::Locale => {
                let cur = markhor_core::read_toml_json(
                    &markhor_core::config_file("language.toml"))
                    .get("locale").and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| std::env::var("LANG")
                        .unwrap_or_default());
                let locales = run_cmd("locale", &["-a"])
                    .map(|o| parse_locales(&o)).unwrap_or_default();
                ("Language & Region".into(),
                 locales.iter().map(|l| opt(l,
                     &markhor_core::names::locale_friendly(l),
                     "Effective at next login. Only languages generated on this machine are listed.",
                     "")).collect(),
                 cur)
            }
            ModalKind::Printer => {
                let printers = run_cmd("lpstat", &["-p"])
                    .map(|o| parse_lpstat(&o)).unwrap_or_default();
                let cur = run_cmd("lpstat", &["-d"]).ok()
                    .and_then(|o| o.rsplit(':').next()
                        .map(|s| s.trim().to_string()))
                    .filter(|s| printers.iter().any(|p| p == s))
                    .unwrap_or_default();
                ("Default Printer".into(),
                 {
                     let descs = run_cmd("lpstat", &["-l", "-p"])
                         .map(|o| parse_lpstat_long(&o))
                         .unwrap_or_default();
                     printers.iter().map(|p| {
                         let desc = descs.iter()
                             .find(|(n, _, _)| n == p)
                             .map(|(_, d, loc)| {
                                 if loc.trim().is_empty() {
                                     d.clone()
                                 } else {
                                     format!("{} · {}", d, loc)
                                 }
                             }).unwrap_or_default();
                         opt(p, &printer_friendly(p, &desc),
                             &format!("Printer queue {} · Per-user default.", p),
                             "")
                     }).collect()
                 },
                 cur)
            }
            ModalKind::PowerProfile => {
                let (profiles, cur) = run_cmd("powerprofilesctl", &["list"])
                    .map(|o| parse_power_profiles(&o)).unwrap_or_default();
                ("Power Profile".into(),
                 profiles.iter().map(|p| opt(p,
                     &markhor_core::names::power_profile_friendly(p),
                     match p.as_str() {
                     "performance" => "Full speed; more heat and battery drain.",
                     "power-saver" => "Slowest clocks; longest battery life.",
                     _ => "Balanced speed and battery life.",
                 }, "")).collect(),
                 cur)
            }
            ModalKind::AccelProfile => {
                // Current profile from the first pointer
                // that reports the libinput property.
                let mut cur = "adaptive".to_string();
                if let Ok(list) = run_cmd("xinput", &["list"]) {
                    for (id, _) in parse_xinput_pointers(&list) {
                        if let Ok(prop) = run_cmd("xinput", &["list-props", &id]) {
                            if let Some(line) = prop.lines()
                                .find(|l| l.contains("Accel Profile Enabled (")
                                    && !l.contains("Default")) {
                                if line.trim_end().ends_with("0, 1") {
                                    cur = "flat".into();
                                }
                                break;
                            }
                        }
                    }
                }
                ("Acceleration Profile".into(), vec![
                    opt("adaptive", "Adaptive",
                        "Pointer accelerates with speed (libinput default).", ""),
                    opt("flat", "Flat",
                        "Constant speed, no acceleration (games/drawing).", ""),
                ], cur)
            }
            ModalKind::FormatFs(dev) => (
                format!("Format {} as",
                    dev.trim_start_matches("/dev/")), vec![
                    opt("ext4", "ext4 — standard Linux",
                        "The usual choice for a Linux partition.", ""),
                    opt("xfs", "XFS — high performance",
                        "High-performance Linux filesystem.", ""),
                    opt("btrfs", "Btrfs — snapshots",
                        "Copy-on-write, snapshots/checksums.", ""),
                    opt("vfat", "FAT32 — Windows/macOS readable",
                        "Readable by Windows/macOS; 4 GB file limit.", ""),
                ], String::new(),
            ),
            ModalKind::UserType(user) => {
                let admins = self.host_snap.as_ref()
                    .map(|s| s.admins.clone()).unwrap_or_default();
                let cur = if admins.iter().any(|a| a == user) {
                    "admin"
                } else { "standard" };
                (format!("Account Type — {}", user), vec![
                    opt("standard", "Standard",
                        "Can use the computer; administrator authentication is asked for system changes.", ""),
                    opt("admin", "Administrator",
                        "Can change system settings and other accounts (sudo group; administrator authentication).", ""),
                ], cur.to_string())
            }
            ModalKind::ProxyMode => {
                let cur = self.host_snap.as_ref()
                    .and_then(|s| s.proxy_mode.clone())
                    .unwrap_or_else(|| "none".into());
                ("Proxy".into(), vec![
                    opt("none", "No proxy",
                        "Connect directly (GNOME proxy mode: none).", ""),
                    opt("manual", "Manual proxy",
                        "Use the host/port below for HTTP/HTTPS (GNOME proxy mode: manual).", ""),
                    opt("auto", "Automatic (PAC)",
                        "Use a proxy auto-config URL if one is set in GNOME settings.", ""),
                ], cur)
            }
            ModalKind::CapsRemap => {
                let cur = markhor_core::read_toml_json(
                    &markhor_core::config_file("keyboard.toml"))
                    .get("caps_remap").and_then(|v| v.as_str())
                    .unwrap_or("none").to_string();
                ("Caps Lock Key".into(), vec![
                    opt("none", "Caps Lock",
                        "The key stays Caps Lock.", ""),
                    opt("control", "Control",
                        "Caps Lock acts as Control (xmodmap; re-applied at login).", ""),
                    opt("escape", "Escape",
                        "Caps Lock acts as Escape (xmodmap; re-applied at login).", ""),
                    opt("super", "Super (Command)",
                        "Caps Lock acts as Super/Command (xmodmap; re-applied at login).", ""),
                ], cur)
            }
            ModalKind::Login(key) => {
                let (title, choices) = login_choices(key);
                let cur = markhor_core::login::LoginCfg::load()
                    .get_str(key).to_string();
                (title.into(),
                 choices.iter().map(|(v, l, d)| opt(v, l, d, "")).collect(),
                 cur)
            }
        };
        if options.is_empty() {
            self.status = format!("No choices available for {}", title);
            self.modal_log(format!("SETTINGS_MODAL open-empty kind={}", kind.log_id()));
            self.draw();
            return;
        }
        // The live value is always selectable, even
        // when its source list no longer contains it.
        if !current.is_empty() && !options.iter().any(|o| o.value == current) {
            // Friendly primary even for a current value
            // missing from the installed list; raw code
            // stays in the detail line.
            let label = match &kind {
                ModalKind::IconTheme | ModalKind::CursorTheme =>
                    markhor_core::names::theme_friendly(&current),
                ModalKind::KeyboardLayout => layout_friendly(&current),
                ModalKind::KeyboardVariant(layout) =>
                    variant_friendly(layout, &current),
                ModalKind::SoundSink | ModalKind::SoundSource =>
                    markhor_core::names::sink_friendly_name(&current),
                ModalKind::DisplayMode(_) =>
                    markhor_core::names::resolution_friendly(&current, None),
                ModalKind::Timezone =>
                    markhor_core::names::timezone_friendly(&current),
                ModalKind::Locale =>
                    markhor_core::names::locale_friendly(&current),
                ModalKind::Printer => printer_friendly(&current, ""),
                ModalKind::PowerProfile =>
                    markhor_core::names::power_profile_friendly(&current),
                _ => current.clone(),
            };
            options.insert(0, opt(&current, &label,
                "Current value (not in the installed list).", ""));
        }
        let want = preselect.unwrap_or(&current);
        let sel = options.iter().position(|o| o.value == want).unwrap_or(0);
        let mut modal = SelectionModal {
            kind: kind.clone(), title, options,
            current: current.clone(),
            filter: String::new(), filter_c: 0,
            sel, scroll: 0,
            sb_drag: None,
            last_scroll: std::time::Instant::now(),
        };
        let geom = self.modal_geom(&modal);
        modal.scroll = modal_scroll_for(sel, 0, geom.visible, modal.options.len());
        // v0.0.224: fresh server keymap for modal keys
        // (RDP layout may not be evdev).
        self.keymap = markhor_appkit::Keymap::load(&self.conn);
        if let Some(sb) = modal_scrollbar(&geom, modal.options.len(), modal.scroll) {
            self.modal_log(format!(
                "SETTINGS_MODAL_SB_GEOM track_x={} track_y={} track_h={} thumb_y={} thumb_h={} max={} visible={} list_x={} list_y={} list_w={} list_h={}",
                sb.track_x, sb.track_y, sb.track_h, sb.thumb_y, sb.thumb_h,
                sb.max_off, geom.visible,
                geom.list.0, geom.list.1, geom.list.2, geom.list.3));
        }
        self.modal_log(format!(
            "SETTINGS_MODAL open kind={} options={} current={:?}",
            kind.log_id(), modal.options.len(), current));
        self.modal = Some(modal);
        self.modal_log_preview();
        self.draw();
    }

    fn modal_highlighted(&self) -> Option<ModalOption> {
        let modal = self.modal.as_ref()?;
        let filtered = modal_filter_indices(&modal.options, &modal.filter);
        let idx = *filtered.get(modal_clamp_sel(modal.sel, filtered.len()))?;
        modal.options.get(idx).cloned()
    }

    fn modal_log_preview(&self) {
        if let Some(modal) = &self.modal {
            let value = self.modal_highlighted()
                .map(|o| o.value).unwrap_or_default();
            self.modal_log(format!(
                "SETTINGS_MODAL preview kind={} value={:?}",
                modal.kind.log_id(), value));
        }
    }

    /// Cancel: drop the modal, write nothing. The
    /// preview never persisted anything, so every
    /// config file is byte-exact as before opening.
    fn modal_cancel(&mut self) {
        if let Some(modal) = self.modal.take() {
            self.status = format!("{} unchanged", modal.title);
            self.modal_log(format!(
                "SETTINGS_MODAL cancel kind={}", modal.kind.log_id()));
        }
        self.draw();
    }

    /// Apply: close, then write through the existing
    /// dispatch action (live-applied by its usual
    /// consumers). Re-applying the current value
    /// writes nothing (modal_outcome).
    fn modal_apply(&mut self) {
        let Some(modal) = self.modal.clone() else { return };
        let chosen = self.modal_highlighted();
        let outcome = modal_outcome(
            true, chosen.as_ref().map(|o| o.value.as_str()), &modal.current);
        self.modal = None;
        match (chosen, outcome) {
            (Some(option), Some(value)) => {
                self.modal_log(format!(
                    "SETTINGS_MODAL apply kind={} value={:?}",
                    modal.kind.log_id(), value));
                {
                    let action = modal_dispatch_action(&modal.kind, &value);
                    self.dispatch_inner(&action);
                    if modal.kind == ModalKind::ColourMode {
                        self.status = format!("Colour mode: {}", option.label);
                        self.draw();
                    }
                }
            }
            _ => {
                self.status = format!("{} unchanged — already selected", modal.title);
                self.modal_log(format!(
                    "SETTINGS_MODAL apply-noop kind={}", modal.kind.log_id()));
                self.draw();
            }
        }
    }

    /// Modal press: consumed entirely while open
    /// (hits take precedence over the page). Click
    /// outside the card cancels; a row click only
    /// highlights (preview), Apply/Enter confirms.
    fn modal_press(&mut self, x: i32, y: i32, detail: u8) {
        let Some(modal) = self.modal.clone() else { return };
        let geom = self.modal_geom(&modal);
        if detail == 4 || detail == 5 {
            if modal_in_rect(geom.list, x, y) {
                let filtered = modal_filter_indices(&modal.options, &modal.filter);
                let max_off = (filtered.len() as i32 - geom.visible as i32).max(0);
                let raw: f64 = if detail == 5 { 3.0 } else { -3.0 };
                let delta = (raw * self.theme.metrics.scroll_factor()) as i32;
                if let Some(m) = &mut self.modal {
                    m.scroll = (m.scroll + delta).clamp(0, max_off);
                    m.last_scroll = std::time::Instant::now();
                }
                self.draw();
            }
            return;
        }
        if detail != 1 {
            if !modal_in_rect(geom.card, x, y) {
                self.modal_cancel();
            }
            return;
        }
        if !modal_in_rect(geom.card, x, y) {
            self.modal_cancel();
            return;
        }
        if modal_in_rect(geom.apply, x, y) {
            self.modal_apply();
            return;
        }
        if modal_in_rect(geom.cancel, x, y) {
            self.modal_cancel();
            return;
        }
        if let Some(r) = geom.search {
            if modal_in_rect(r, x, y) {
                self.draw();
                return;
            }
        }
        // v0.0.224: scrollbar gutter before row hits —
        // a press on the thumb/track drags/pages, it
        // must never select the row underneath.
        {
            let m = self.theme.metrics.clone();
            let filtered = modal_filter_indices(&modal.options, &modal.filter);
            if modal_scrollbar_shown(&modal, &m) {
                if let Some(sb) = modal_scrollbar(&geom, filtered.len(), modal.scroll) {
                    if x >= sb.track_x - m.spacing_xs
                        && x < sb.track_x + 5 + m.spacing_xs
                        && y >= sb.track_y && y < sb.track_y + sb.track_h {
                        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
                            if let Some(mm) = &mut self.modal {
                                mm.sb_drag = Some((y - sb.thumb_y, sb.track_y,
                                    sb.track_h, sb.thumb_h, sb.max_off));
                                mm.last_scroll = std::time::Instant::now();
                            }
                            self.modal_log(format!(
                                "SETTINGS_MODAL_SB_DRAG_BEGIN offset={} max={} grab={} thumb_y={} thumb_h={} track_x={} track_y={} track_h={} sel={}",
                                modal.scroll.clamp(0, sb.max_off), sb.max_off,
                                y - sb.thumb_y, sb.thumb_y, sb.thumb_h,
                                sb.track_x, sb.track_y, sb.track_h, modal.sel));
                        } else {
                            let next = markhor_appkit::scrollbar_click_scroll(
                                y, sb.track_y, sb.track_h,
                                modal.scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                                m.scrollbar_click == "position");
                            if let Some(mm) = &mut self.modal {
                                mm.scroll = next;
                                mm.last_scroll = std::time::Instant::now();
                            }
                            self.modal_log(format!(
                                "SETTINGS_MODAL_SB_TRACK offset={} max={} sel={}",
                                next, sb.max_off, modal.sel));
                        }
                        self.draw();
                        return;
                    }
                }
            }
        }
        if modal_in_rect(geom.list, x, y) {
            let row = (y - geom.list.1) / geom.row_h.max(1);
            let filtered = modal_filter_indices(&modal.options, &modal.filter);
            let sel = modal.scroll + row;
            if sel >= 0 && (sel as usize) < filtered.len() {
                if let Some(m) = &mut self.modal {
                    m.sel = sel as usize;
                }
                self.modal_log_preview();
                self.draw();
            }
        }
    }

    /// Modal keys: Up/Down preview, Enter applies,
    /// Esc cancels, Tab swaps filter/path focus,
    /// typing edits the focused field.
    fn modal_key(&mut self, detail: u8, state: u16) {
        let Some(modal) = self.modal.clone() else { return };
        // v0.0.224: keysym decode (RDP layouts), evdev
        // keycode table only as the unmapped fallback.
        let key = match &self.keymap {
            Some(km) => km.decode(detail, state),
            None => markhor_appkit::decode_key(detail, state),
        };
        let Some(key) = key else { return };
        match key {
            markhor_appkit::Key::Escape => self.modal_cancel(),
            markhor_appkit::Key::Enter => self.modal_apply(),
            markhor_appkit::Key::Up | markhor_appkit::Key::Down => {
                let delta = if key == markhor_appkit::Key::Down { 1 } else { -1 };
                let filtered = modal_filter_indices(&modal.options, &modal.filter);
                let sel = modal_move(modal.sel, delta, filtered.len());
                let geom = self.modal_geom(&modal);
                if let Some(m) = &mut self.modal {
                    m.sel = sel;
                    m.scroll = modal_scroll_for(sel, m.scroll, geom.visible, filtered.len());
                }
                self.modal_log_preview();
                self.draw();
            }
            markhor_appkit::Key::Tab => {}
            _ => {
                let has_search = modal_has_search(modal.options.len());
                if has_search {
                    let mut changed = false;
                    if let Some(m) = &mut self.modal {
                        changed = markhor_appkit::edit_line(
                            &mut m.filter, &mut m.filter_c, &key);
                        if changed {
                            m.sel = 0;
                            m.scroll = 0;
                        }
                    }
                    if changed {
                        self.modal_log_preview();
                        self.draw();
                    }
                }
            }
        }
    }

    /// Cached decoded thumbnail, downscaled to at
    /// most `px` on the long side before caching
    /// (a full-size wallpaper surface must not stay
    /// resident). PNG decodes in-process, JPEG etc.
    /// via the shared ImageMagick thumb cache.
    fn thumb(&mut self, path: &std::path::Path, px: i32) -> Option<cairo::ImageSurface> {
        let key = format!("{}@{}", path.display(), px);
        if let Some(hit) = self.thumb_cache.get(&key) {
            return hit.clone();
        }
        let loaded = markhor_appkit::load_image_cached(path, px)
            .map(|surf| scale_surface(&surf, px));
        self.thumb_cache.insert(key, loaded.clone());
        loaded
    }

    /// Cursor glyph surface for a theme, first
    /// loadable name wins; None -> specimen preview.
    fn cursor_surface(&mut self, theme: &str, names: &[&str], size: i32)
        -> Option<cairo::ImageSurface>
    {
        let key = format!("cursor:{}:{}:{}", theme, names.join("/"), size);
        if let Some(hit) = self.thumb_cache.get(&key) {
            return hit.clone();
        }
        let mut loaded = None;
        for name in names {
            let Some(file) = cursor_file(theme, name) else { continue };
            let Ok(bytes) = std::fs::read(&file) else { continue };
            let Some((w, h, pixels)) = parse_xcursor(&bytes, size) else { continue };
            if let Ok(mut surf) = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h) {
                let stride = surf.stride() as usize;
                if let Ok(mut data) = surf.data() {
                    for row in 0..h as usize {
                        let src = &pixels[row * w as usize * 4..(row + 1) * w as usize * 4];
                        data[row * stride..row * stride + w as usize * 4]
                            .copy_from_slice(src);
                    }
                }
                surf.mark_dirty();
                loaded = Some(surf);
                break;
            }
        }
        self.thumb_cache.insert(key, loaded.clone());
        loaded
    }

    /// Paint the modal overlay (scene node 30, full
    /// window, painted last). Opaque card over a
    /// scrim — shaped/opaque with the compositor
    /// off, since every pixel is painted into the
    /// retained surface, never blended by a comp.
    fn paint_modal(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &Theme) {
        let Some(modal) = self.modal.clone() else { return };
        let geom = self.modal_geom(&modal);
        let (cx, cy, cw, ch) = geom.card;
        // Scrim: shared black, never colors.text (near-white
        // in dark mode washed the window grey instead of
        // dimming it, 2026-12-21 grey-slab defect).
        markhor_render::paint_scrim(ctx, 0.0, 0.0,
            self.w as f64, self.h as f64);
        markhor_render::draw_shadow(ctx, m, cx as f64, cy as f64, cw as f64, ch as f64, m.card_radius);
        markhor_render::fill_rounded(ctx, cx as f64, cy as f64, cw as f64, ch as f64,
                                m.card_radius, t.colors.c(&t.colors.surface));
        markhor_render::stroke_rounded(ctx, cx as f64, cy as f64, cw as f64, ch as f64,
                                  m.card_radius, t.colors.c(&t.colors.border), 1.0);
        // Title + current value.
        markhor_render::draw_text_box_vcenter(ctx, geom.title.0 as f64, geom.title.1 as f64,
            geom.title.2 as f64, geom.title.3 as f64, &m.font_family,
            m.title_font_size, markhor_render::Weight::Bold,
            t.colors.c(&t.colors.text), &modal.title, false);
        if !modal.current.is_empty() {
            let cur = format!("Current: {}", modal.options.iter()
                .find(|o| o.value == modal.current)
                .map(|o| o.label.clone())
                .unwrap_or_else(|| modal.current.clone()));
            let (tw, _) = markhor_render::text_size(ctx, &m.font_family, m.small_font_size,
                                               markhor_render::Weight::Normal, &cur);
            markhor_render::draw_text_box_vcenter(ctx,
                (geom.title.0 + geom.title.2) as f64 - tw, geom.title.1 as f64,
                tw, geom.title.3 as f64, &m.font_family, m.small_font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary), &cur, false);
        }
        // Search filter (long lists).
        if let Some(r) = geom.search {
            let mut hits_tmp = markhor_appkit::Hits::default();
            markhor_appkit::text_field(ctx, &mut hits_tmp, r.0, r.1, r.2,
                &modal.filter, modal.filter_c, true,
                "Search", "modal:filter", m, t);
        }
        // Option list.
        let (lx, ly, lw, lh) = geom.list;
        markhor_render::fill_rounded(ctx, lx as f64, ly as f64, lw as f64, lh as f64,
                                m.radius_md, t.colors.c(&t.colors.background));
        markhor_render::stroke_rounded(ctx, lx as f64, ly as f64, lw as f64, lh as f64,
                                  m.radius_md, t.colors.c(&t.colors.border), 1.0);
        let filtered = modal_filter_indices(&modal.options, &modal.filter);
        let sel = modal_clamp_sel(modal.sel, filtered.len());
        if filtered.is_empty() {
            markhor_render::draw_text_box_vcenter(ctx, (lx + m.spacing_sm) as f64, ly as f64,
                (lw - 2 * m.spacing_sm).max(0) as f64, geom.row_h as f64,
                &m.font_family, m.font_size, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary), "No matches", false);
        }
        let _ = ctx.save();
        ctx.rectangle(lx as f64, ly as f64, lw as f64, lh as f64);
        ctx.clip();
        for row in 0..geom.visible {
            let fi = modal.scroll as usize + row;
            let Some(&oi) = filtered.get(fi) else { break };
            let option = &modal.options[oi];
            let ry = ly + row as i32 * geom.row_h;
            let highlighted = fi == sel;
            // Label + checkmark sit on this bubble: filled
            // pair solid (was raw accent at 0.85 + white).
            let (sel_fill, sel_ink) = t.colors.accent_pair();
            if highlighted {
                markhor_render::draw_selection_bubble(ctx,
                    (lx + 4) as f64, (ry + 2) as f64, (lw - 8) as f64,
                    (geom.row_h - 4) as f64, m.selection_radius, sel_fill);
            }
            let fg = if highlighted {
                sel_ink
            } else {
                t.colors.c(&t.colors.text)
            };
            let mut tx = lx + m.spacing_sm;
            match modal.kind {
                ModalKind::DefaultApp(_) => {
                    self.icons.draw_icon(ctx, &option.icon, &option.label,
                        tx as f64, (ry + (geom.row_h - 20) / 2) as f64, 20.0);
                    tx += 20 + m.spacing_sm;
                }
                _ => {}
            }
            // Font rows are set in their own family —
            // the list itself previews.
            let family = if modal.kind == ModalKind::FontFamily {
                option.value.as_str()
            } else {
                m.font_family.as_str()
            };
            let mark_w = if option.value == modal.current { 22 } else { 0 };
            markhor_render::draw_text_box_vcenter(ctx, tx as f64, ry as f64,
                (lx + lw - tx - m.spacing_sm - mark_w).max(0) as f64,
                geom.row_h as f64, family, m.font_size,
                markhor_render::Weight::Normal, fg, &option.label, false);
            if option.value == modal.current {
                markhor_render::draw_text_box_vcenter(ctx,
                    (lx + lw - m.spacing_sm - 18) as f64, ry as f64, 18.0,
                    geom.row_h as f64, &m.font_family, m.font_size,
                    markhor_render::Weight::Semibold, fg, "✓", true);
            }
        }
        let _ = ctx.restore();
        // List scrollbar thumb (v0.0.224: shared
        // geometry with press/drag, paint gated on
        // scrollbar_visibility).
        if modal_scrollbar_shown(&modal, m) {
            if let Some(sb) = modal_scrollbar(&geom, filtered.len(), modal.scroll) {
                markhor_render::fill_rounded(ctx, sb.track_x as f64, sb.thumb_y as f64, 5.0,
                    sb.thumb_h as f64, m.radius_xs,
                    t.colors.c(&t.colors.text_secondary).with_alpha(0.7));
            }
        }
        // Preview pane.
        let (px, py, pw, ph) = geom.preview;
        markhor_render::fill_rounded(ctx, px as f64, py as f64, pw as f64, ph as f64,
                                m.radius_md, t.colors.c(&t.colors.background));
        markhor_render::stroke_rounded(ctx, px as f64, py as f64, pw as f64, ph as f64,
                                  m.radius_md, t.colors.c(&t.colors.border), 1.0);
        let highlighted = filtered.get(sel)
            .and_then(|&oi| modal.options.get(oi)).cloned();
        self.paint_modal_preview(ctx, geom.preview, &modal,
                                 highlighted.as_ref(), m, t);
        // Footer hint + Cancel/Apply (manual paint;
        // modal_press hit-tests the same rects).
        // v0.0.245: stacked hint wraps in full above
        // the buttons; inline hint unchanged.
        if geom.hint.2 > 80 {
            let (hint_measured_h, hint_lines, hint_trunc) =
                markhor_render::wrapped_text_height(ctx,
                    geom.hint.2 as f64, &m.font_family,
                    m.small_font_size, markhor_render::Weight::Normal,
                    MODAL_HINT,
                    if geom.hint_stacked { 0 } else { 1 });
            if geom.hint_stacked {
                markhor_render::draw_text_multiline(ctx,
                    geom.hint.0 as f64, geom.hint.1 as f64,
                    geom.hint.2 as f64, &m.font_family,
                    m.small_font_size, markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary),
                    MODAL_HINT, 0, false);
            } else {
                markhor_render::draw_text_box_vcenter(ctx,
                    geom.hint.0 as f64, geom.hint.1 as f64,
                    geom.hint.2 as f64, geom.hint.3 as f64,
                    &m.font_family, m.small_font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary),
                    MODAL_HINT, false);
            }
            self.modal_log(format!(
                "SETTINGS_MODAL_FOOTER w={} h={} card_y={} card_h={} hint_x={} hint_y={} hint_w={} hint_h={} stacked={} hint_lines={} hint_measured_h={} hint_trunc={} apply_y={} apply_h={} card_bottom={}",
                self.w, self.h, geom.card.1, geom.card.3,
                geom.hint.0, geom.hint.1, geom.hint.2,
                geom.hint.3, geom.hint_stacked as i32,
                hint_lines, hint_measured_h.ceil() as i32,
                hint_trunc as i32, geom.apply.1, geom.apply.3,
                geom.card.1 + geom.card.3));
        }
        for (rect, label, active) in [
            (geom.cancel, "Cancel", false),
            (geom.apply, "Apply", true),
        ] {
            let (col, fg) = if active {
                t.colors.accent_pair()
            } else {
                (t.colors.c(&t.colors.background), t.colors.c(&t.colors.text))
            };
            markhor_render::fill_rounded(ctx, rect.0 as f64, rect.1 as f64,
                rect.2 as f64, rect.3 as f64, m.control_radius, col);
            markhor_render::stroke_rounded(ctx, rect.0 as f64, rect.1 as f64,
                rect.2 as f64, rect.3 as f64, m.control_radius,
                t.colors.c(&t.colors.border), 1.0);
            markhor_render::draw_text_box_vcenter(ctx, rect.0 as f64, rect.1 as f64,
                rect.2 as f64, rect.3 as f64, &m.font_family, m.font_size,
                markhor_render::Weight::Semibold, fg, label, true);
        }
    }

    /// Live preview of the highlighted option. Pure
    /// paint: reads files / builtin palettes / a
    /// throwaway IconCache, writes nothing.
    fn paint_modal_preview(&mut self, ctx: &cairo::Context,
                           rect: (i32, i32, i32, i32), modal: &SelectionModal,
                           option: Option<&ModalOption>,
                           m: &markhor_theme::Metrics, t: &Theme) {
        let pad = m.spacing_sm.max(4);
        let x = rect.0 + pad;
        let w = (rect.2 - 2 * pad).max(0);
        let mut y = rect.1 + pad;
        markhor_render::draw_text_box(ctx, x as f64, y as f64, w as f64,
            &m.font_family, m.small_font_size, markhor_render::Weight::Semibold,
            t.colors.c(&t.colors.text_secondary), "PREVIEW", false);
        y += markhor_render::line_height(m, m.small_font_size).ceil() as i32
            + m.spacing_sm;
        // Caption block pinned to the pane bottom.
        // v0.0.227: caption height derived from the
        // label + 2 detail lines (was literal 58) and
        // preview content below STRETCHES to fill the
        // body — the icon grid used to end ~55% down
        // the pane with a dead band above the caption
        // (owner Icon Theme screenshot).
        // v0.0.244: caption height is MEASURED from the
        // wrapped label (<=2 lines; was one ellipsised
        // line) and detail. The detail line budget
        // grows past the old fixed 2 when the pane is
        // narrow/large-text (Time Zone detail needs
        // ~5 lines at font20/480), bounded to half the
        // pane so the body always keeps room; the body
        // detail below is then only drawn when it fits
        // in full, so no ellipsised duplicate remains.
        let (cap_label, cap_detail) = if let Some(option) = option {
            let mut detail = option.detail.clone();
            if matches!(modal.kind, ModalKind::ThemeMode | ModalKind::ColourMode) {
                // v0.0.229: appearance never touches the
                // wallpaper (paired Aurora swaps itself).
                detail = format!("{} Your wallpaper stays as set.", detail);
            }
            let label = if option.value == modal.current {
                format!("{} (current)", option.label)
            } else {
                option.label.clone()
            };
            (label, detail)
        } else {
            ("Nothing highlighted".into(),
             "Clear the search to see every choice.".into())
        };
        let cap_label_h = markhor_render::wrapped_text_height(ctx, w as f64,
            &m.font_family, m.font_size, markhor_render::Weight::Semibold,
            &cap_label, 2).0.ceil() as i32;
        let small_lh = markhor_render::line_height(m, m.small_font_size)
            .ceil() as i32;
        let cap_detail_lines = if cap_detail.is_empty() {
            0
        } else {
            let budget = (rect.3 / 2 - cap_label_h - m.spacing_xs).max(0);
            (budget / small_lh.max(1)).max(2)
        };
        let cap_detail_h = if cap_detail.is_empty() {
            0
        } else {
            markhor_render::wrapped_text_height(ctx, w as f64,
                &m.font_family, m.small_font_size,
                markhor_render::Weight::Normal, &cap_detail,
                cap_detail_lines).0.ceil() as i32
        };
        // v0.0.244: host-picker previews already carry
        // label + sample + detail in the body; on a
        // narrow preview column the pinned caption is
        // pure duplication that starves the body (its
        // measured height left 112 px for a 3-block
        // preview at font20/480, ellipsising the live
        // sample). Suppress it there — the body label
        // takes the "(current)" marker instead. Wide
        // previews and every other kind keep the
        // measured caption exactly.
        let host_preview = matches!(modal.kind,
            ModalKind::KeyboardLayout | ModalKind::KeyboardVariant(_)
            | ModalKind::SoundSink | ModalKind::SoundSource
            | ModalKind::SoundPort(_) | ModalKind::AlertSound
            | ModalKind::DisplayMode(_)
            | ModalKind::DisplayRotation(_)
            | ModalKind::DisplayArrange(_)
            | ModalKind::Timezone | ModalKind::Locale
            | ModalKind::Printer | ModalKind::PowerProfile
            | ModalKind::AccelProfile | ModalKind::FormatFs(_)
            | ModalKind::UserType(_) | ModalKind::ProxyMode
            | ModalKind::CapsRemap);
        // v0.0.245: suppression threshold follows the
        // preview minimum's text-size growth (260 at
        // default, 296 at font20) so the wider narrow
        // preview does not regain the duplicative
        // caption and starve the body again.
        let caption_min = 260
            + ((m.font_size - 11.0).max(0.0) as i32) * 4;
        let show_caption = !(host_preview && rect.2 < caption_min);
        let caption_h = if show_caption {
            cap_label_h
                + if cap_detail.is_empty() { 0 }
                  else { m.spacing_xs + cap_detail_h }
        } else {
            0
        };
        let body_h = (rect.1 + rect.3 - pad - caption_h - y).max(0);
        let body = (x, y, w, body_h);
        if let Some(option) = option {
            match &modal.kind {
                ModalKind::FontFamily => {
                    let fam = option.value.as_str();
                    let mut ly = body.1;
                    // v0.0.227: specimen lines distribute
                    // over the whole body height.
                    let step = (body.3 / 4).max(24);
                    for (size, text) in [
                        (30.0, "AaBbCcDd"),
                        (m.heading_font_size, "EeFfGgHh 0123456789"),
                        (m.font_size, "The quick brown fox jumps over the lazy dog."),
                        (m.small_font_size, "Pack my box with five dozen liquor jugs."),
                    ] {
                        if ly + (size as i32) > body.1 + body.3 { break; }
                        markhor_render::draw_text_box(ctx, body.0 as f64, ly as f64,
                            body.2 as f64, fam, size, markhor_render::Weight::Normal,
                            t.colors.c(&t.colors.text), text, false);
                        ly += step.max((size * 1.5) as i32 + m.spacing_xs);
                    }
                }
                ModalKind::IconTheme => {
                    if self.modal_icons.as_ref().map(|(n, _)| n.as_str())
                        != Some(option.value.as_str())
                    {
                        let mut cache = markhor_render::IconCache::new(&option.value);
                        cache.set_mac_remap(m.mac_style_icons);
                        self.modal_icons = Some((option.value.clone(), cache));
                    }
                    // Same samples the scan-time gate resolved
                    // (markhor_render::ICON_PREVIEW_SAMPLES), so the
                    // preview can never promise what the list
                    // did not verify.
                    let samples = markhor_render::ICON_PREVIEW_SAMPLES;
                    let cols = 3;
                    let cell_w = (body.2 / cols).max(1);
                    // v0.0.227: two grid rows fill the
                    // body (was fixed 84 px pitch ending
                    // mid-pane); icon grows with the cell.
                    let rows = ((samples.len() as i32 + cols - 1) / cols).max(1);
                    let cell_h = (body.3 / rows).max(64);
                    let icon = ((cell_h - 36) as f64).clamp(48.0, 96.0);
                    if let Some((_, cache)) = &mut self.modal_icons {
                        for (i, (name, label)) in samples.iter().enumerate() {
                            let cxp = body.0 + (i as i32 % cols) * cell_w;
                            let cyp = body.1 + (i as i32 / cols) * cell_h;
                            if cyp + cell_h > body.1 + body.3 + 20 { break; }
                            let icon_y = cyp + ((cell_h - 28) - icon as i32) / 2;
                            cache.draw_icon(ctx, name, label,
                                cxp as f64 + (cell_w as f64 - icon) / 2.0,
                                icon_y as f64, icon);
                            markhor_render::draw_text_box_vcenter(ctx, cxp as f64,
                                (cyp + cell_h - 28) as f64, cell_w as f64, 18.0,
                                &m.font_family, m.small_font_size,
                                markhor_render::Weight::Normal,
                                t.colors.c(&t.colors.text_secondary), label, true);
                        }
                    }
                }
                ModalKind::ThemeMode | ModalKind::ColourMode => {
                    // Mini window in the highlighted
                    // mode's builtin palette (exactly
                    // what Theme::set_mode writes).
                    let bt = Theme::builtin(&option.value);
                    let (wx, wy, ww, wh) = (body.0, body.1, body.2,
                                            body.3);
                    markhor_render::fill_rounded(ctx, wx as f64, wy as f64,
                        ww as f64, wh as f64, m.radius_md,
                        bt.colors.c(&bt.colors.background));
                    markhor_render::stroke_rounded(ctx, wx as f64, wy as f64,
                        ww as f64, wh as f64, m.radius_md,
                        bt.colors.c(&bt.colors.border), 1.0);
                    // Title bar + traffic lights.
                    markhor_render::fill_rounded(ctx, wx as f64, wy as f64,
                        ww as f64, 30.0, m.radius_md,
                        bt.colors.c(&bt.colors.surface));
                    for (i, col) in [&bt.colors.traffic_close,
                                     &bt.colors.traffic_min,
                                     &bt.colors.traffic_max].iter().enumerate() {
                        ctx.arc(wx as f64 + 16.0 + i as f64 * 20.0,
                                wy as f64 + 15.0, 6.0, 0.0,
                                std::f64::consts::TAU);
                        markhor_render::set(ctx, bt.colors.c(col.as_str()));
                        let _ = ctx.fill();
                    }
                    markhor_render::draw_text_box_vcenter(ctx,
                        (wx + 76) as f64, wy as f64, (ww - 84).max(0) as f64,
                        30.0, &m.font_family, m.small_font_size,
                        markhor_render::Weight::Semibold,
                        bt.colors.c(&bt.colors.text), "Window", false);
                    // Sidebar + content card + text lines.
                    let sb_w = (ww / 3).max(40);
                    markhor_render::fill_rounded(ctx, wx as f64, (wy + 38) as f64,
                        sb_w as f64, (wh - 46).max(0) as f64, m.radius_sm,
                        bt.colors.c(&bt.colors.surface));
                    // Mirrors the real selected row (filled
                    // pair solid), though no label sits here.
                    markhor_render::draw_selection_bubble(ctx, (wx + 6) as f64,
                        (wy + 46) as f64, (sb_w - 12).max(0) as f64, 22.0,
                        m.selection_radius, bt.colors.accent_pair().0);
                    let card_x = wx + sb_w + m.spacing_sm;
                    let card_w = (wx + ww - m.spacing_sm - card_x).max(0);
                    markhor_render::fill_rounded(ctx, card_x as f64, (wy + 38) as f64,
                        card_w as f64, (wh - 46).max(0) as f64, m.radius_sm,
                        bt.colors.c(&bt.colors.surface));
                    for i in 0..3 {
                        let lw = (card_w - 24) * [90, 70, 80][i] / 100;
                        markhor_render::fill_rounded(ctx, (card_x + 12) as f64,
                            (wy + 52 + i as i32 * 22) as f64, lw.max(0) as f64, 9.0,
                            4.0, bt.colors.c(if i == 0 {
                                &bt.colors.text
                            } else {
                                &bt.colors.text_secondary
                            }).with_alpha(0.75));
                    }
                    // Accent button.
                    let bw = 84.min(card_w - 24).max(0);
                    if bw > 0 && wh > 130 {
                        // The preview must show the button the
                        // user will actually get (filled pair).
                        let (fill, ink) = bt.colors.accent_pair();
                        markhor_render::fill_rounded(ctx, (card_x + 12) as f64,
                            (wy + wh - 44) as f64, bw as f64, 26.0,
                            m.control_radius, fill);
                        markhor_render::draw_text_box_vcenter(ctx,
                            (card_x + 12) as f64, (wy + wh - 44) as f64,
                            bw as f64, 26.0, &m.font_family, m.small_font_size,
                            markhor_render::Weight::Semibold,
                            ink, "Button", true);
                    }
                }
                ModalKind::CursorTheme => {
                    let glyphs: [(&[&str], &str); 4] = [
                        (&["left_ptr", "default", "arrow"], "Arrow"),
                        (&["pointer", "hand2", "hand"], "Link"),
                        (&["xterm", "text"], "Text"),
                        (&["watch", "wait", "progress"], "Busy"),
                    ];
                    let cols = 2;
                    let cell_w = (body.2 / cols).max(1);
                    let cell_h = (body.3 / 2).max(72);
                    let mut any = false;
                    for (i, (names, label)) in glyphs.iter().enumerate() {
                        let cxp = body.0 + (i as i32 % cols) * cell_w;
                        let cyp = body.1 + (i as i32 / cols) * cell_h;
                        if let Some(surf) = self.cursor_surface(
                            &option.value, names, t.cursor_size) {
                            any = true;
                            let (iw, ih) = (surf.width() as f64, surf.height() as f64);
                            let want = ((cell_h - 36) as f64).clamp(52.0, 96.0);
                            let s = (want / iw.max(1.0)).min(want / ih.max(1.0)).min(3.0);
                            let _ = ctx.save();
                            ctx.translate(cxp as f64 + (cell_w as f64 - iw * s) / 2.0,
                                          cyp as f64);
                            ctx.scale(s, s);
                            let _ = ctx.set_source_surface(&surf, 0.0, 0.0);
                            let _ = ctx.paint();
                            let _ = ctx.restore();
                        }
                        markhor_render::draw_text_box_vcenter(ctx, cxp as f64,
                            (cyp + cell_h - 28) as f64, cell_w as f64, 18.0,
                            &m.font_family, m.small_font_size,
                            markhor_render::Weight::Normal,
                            t.colors.c(&t.colors.text_secondary), label, true);
                    }
                    if !any {
                        // Specimen fallback: name + size
                        // with a drawn arrow at that size.
                        let s = t.cursor_size as f64;
                        let (ax, ay) = (body.0 as f64 + 8.0, body.1 as f64 + 8.0);
                        ctx.move_to(ax, ay);
                        ctx.line_to(ax, ay + s);
                        ctx.line_to(ax + s * 0.42, ay + s * 0.72);
                        ctx.line_to(ax + s * 0.62, ay + s * 1.12);
                        ctx.line_to(ax + s * 0.82, ay + s * 1.02);
                        ctx.line_to(ax + s * 0.62, ay + s * 0.64);
                        ctx.line_to(ax + s * 0.95, ay + s * 0.64);
                        ctx.close_path();
                        markhor_render::set(ctx, t.colors.c(&t.colors.text));
                        let _ = ctx.fill();
                        markhor_render::draw_text_multiline(ctx,
                            (body.0 + 8) as f64, (body.1 + 84) as f64,
                            body.2 as f64, &m.font_family, m.font_size,
                            markhor_render::Weight::Normal,
                            t.colors.c(&t.colors.text_secondary),
                            &format!("{} at {} px (glyph files not loadable for a preview)",
                                     option.value, t.cursor_size), 3, false);
                    }
                }
                ModalKind::DefaultApp(_) => {
                    let block_y = body.1 + ((body.3 - 96) / 2).max(0);
                    self.icons.draw_icon_app(ctx, &option.icon, &option.label,
                        "", body.0 as f64, block_y as f64, 96.0);
                    markhor_render::draw_text_box(ctx, (body.0 + 108) as f64,
                        (block_y + 16) as f64, (body.2 - 108).max(0) as f64,
                        &m.font_family, m.heading_font_size,
                        markhor_render::Weight::Bold, t.colors.c(&t.colors.text),
                        &option.label, false);
                    markhor_render::draw_text_box(ctx, (body.0 + 108) as f64,
                        (block_y + 48) as f64, (body.2 - 108).max(0) as f64,
                        &m.font_family, m.small_font_size,
                        markhor_render::Weight::Normal,
                        t.colors.c(&t.colors.text_secondary),
                        &format!("{}.desktop", option.value), false);
                }
                ModalKind::MinimiseEffect => {
                    // Window -> Dock diagram per effect.
                    let dock_y = body.1 + body.3 - 26;
                    markhor_render::fill_rounded(ctx, body.0 as f64, dock_y as f64,
                        body.2 as f64, 20.0, m.radius_sm,
                        t.colors.c(&t.colors.surface));
                    markhor_render::stroke_rounded(ctx, body.0 as f64, dock_y as f64,
                        body.2 as f64, 20.0, m.radius_sm,
                        t.colors.c(&t.colors.border), 1.0);
                    let win_w = (body.2 * 2 / 3).max(40);
                    let win_x = body.0 + (body.2 - win_w) / 2;
                    let win_h = (body.3 - 70).max(30);
                    match option.value.as_str() {
                        "slide" => {
                            for i in 0..3 {
                                let off = i * 18;
                                markhor_render::stroke_rounded(ctx,
                                    win_x as f64, (body.1 + off) as f64,
                                    win_w as f64, win_h as f64, m.radius_sm,
                                    t.colors.c(&t.colors.accent)
                                        .with_alpha(0.35 + 0.3 * i as f64), 1.5);
                            }
                        }
                        "genie" => {
                            markhor_render::stroke_rounded(ctx, win_x as f64,
                                body.1 as f64, win_w as f64,
                                (win_h / 2).max(20) as f64, m.radius_sm,
                                t.colors.c(&t.colors.accent), 1.5);
                            let dock_cx = (body.0 + body.2 / 2) as f64;
                            for fx in [0.0, 0.25, 0.5, 0.75, 1.0] {
                                ctx.move_to(win_x as f64 + win_w as f64 * fx,
                                            (body.1 + win_h / 2) as f64);
                                ctx.curve_to(
                                    win_x as f64 + win_w as f64 * fx,
                                    dock_y as f64 - 30.0,
                                    dock_cx, dock_y as f64 - 30.0,
                                    dock_cx, dock_y as f64);
                                markhor_render::set(ctx,
                                    t.colors.c(&t.colors.accent).with_alpha(0.6));
                                ctx.set_line_width(1.2);
                                let _ = ctx.stroke();
                            }
                        }
                        _ => {
                            for i in 0..3 {
                                let shrink = i * 22;
                                markhor_render::stroke_rounded(ctx,
                                    (win_x + shrink / 2) as f64,
                                    (body.1 + shrink / 2) as f64,
                                    (win_w - shrink).max(10) as f64,
                                    (win_h - shrink).max(10) as f64,
                                    m.radius_sm,
                                    t.colors.c(&t.colors.accent)
                                        .with_alpha(0.35 + 0.3 * i as f64), 1.5);
                            }
                        }
                    }
                }
                ModalKind::HotEdge(c) => {
                    let (sx, sy, sw, sh) = (body.0, body.1, body.2,
                                            body.3);
                    markhor_render::fill_rounded(ctx, sx as f64, sy as f64,
                        sw as f64, sh as f64, m.radius_md,
                        t.colors.c(&t.colors.surface));
                    markhor_render::stroke_rounded(ctx, sx as f64, sy as f64,
                        sw as f64, sh as f64, m.radius_md,
                        t.colors.c(&t.colors.border), 1.0);
                    let (hx, hy) = match c.as_str() {
                        "tl" => (sx, sy),
                        "tr" => (sx + sw - 34, sy),
                        "bl" => (sx, sy + sh - 34),
                        _ => (sx + sw - 34, sy + sh - 34),
                    };
                    markhor_render::fill_rounded(ctx, hx as f64, hy as f64,
                        34.0, 34.0, m.radius_sm,
                        t.colors.c(&t.colors.accent).with_alpha(0.85));
                    markhor_render::draw_text_box_vcenter(ctx, sx as f64,
                        (sy + sh / 2 - 12) as f64, sw as f64, 24.0,
                        &m.font_family, m.font_size,
                        markhor_render::Weight::Semibold,
                        t.colors.c(&t.colors.text), &option.label, true);
                }
                ModalKind::PerformanceMode => {
                    let bars: [(&str, f64); 3] = [
                        ("Effects", match option.value.as_str() {
                            "full" => 1.0, "reduced" => 0.25, _ => 0.65 }),
                        ("Speed", match option.value.as_str() {
                            "full" => 0.6, "reduced" => 1.0, _ => 0.85 }),
                        ("Battery", match option.value.as_str() {
                            "full" => 0.55, "reduced" => 0.95, _ => 0.8 }),
                    ];
                    let mut by = body.1 + 6;
                    let bar_step = (body.3 / 3).max(34);
                    for (label, frac) in bars {
                        markhor_render::draw_text_box(ctx, body.0 as f64, by as f64,
                            70.0, &m.font_family, m.small_font_size,
                            markhor_render::Weight::Normal,
                            t.colors.c(&t.colors.text_secondary), label, false);
                        let track_x = body.0 + 76;
                        let track_w = (body.2 - 76).max(0);
                        markhor_render::fill_rounded(ctx, track_x as f64,
                            (by + 2) as f64, track_w as f64, 10.0, 5.0,
                            t.colors.c(&t.colors.border).with_alpha(0.6));
                        markhor_render::fill_rounded(ctx, track_x as f64,
                            (by + 2) as f64, track_w as f64 * frac, 10.0, 5.0,
                            t.colors.c(&t.colors.accent));
                        by += bar_step;
                    }
                }
                ModalKind::Login(key) => {
                    let mut cfg = markhor_core::login::LoginCfg::load();
                    cfg.set_str(key, &option.value);
                    paint_login_preview(ctx, body, &cfg, m, t);
                }
                ModalKind::KeyboardLayout | ModalKind::KeyboardVariant(_)
                | ModalKind::SoundSink | ModalKind::SoundSource
                | ModalKind::SoundPort(_) | ModalKind::AlertSound
                | ModalKind::DisplayMode(_)
                | ModalKind::DisplayRotation(_)
                | ModalKind::DisplayArrange(_)
                | ModalKind::Timezone | ModalKind::Locale
                | ModalKind::Printer | ModalKind::PowerProfile
                | ModalKind::AccelProfile | ModalKind::FormatFs(_)
                | ModalKind::UserType(_) | ModalKind::ProxyMode
                | ModalKind::CapsRemap => {
                    // v0.0.214 host pickers: big label,
                    // detail, and a kind-specific sample
                    // (display aspect rect, keyboard row,
                    // zone/locale live sample).
                    // v0.0.244: sequential advance by the
                    // MEASURED wrapped height of each block
                    // + spacing tokens. The old fixed
                    // offsets (label +64, sample one
                    // card_row_height) overprinted wrapped
                    // lines at large text / narrow width
                    // (Time Zone preview at font20/480 and
                    // /640: sample over label line 2, detail
                    // over sample and over the caption).
                    let body_bottom = body.1 + body.3;
                    // Measured line budget: largest line
                    // count (<= cap) whose wrapped height
                    // fits the remaining body height.
                    let fit_lines = |text: &str, size: f64,
                                     weight: markhor_render::Weight,
                                     cap: i32, avail: i32| -> i32 {
                        let mut lines = 1;
                        for n in 1..=cap {
                            let h = markhor_render::wrapped_text_height(ctx,
                                body.2 as f64, &m.font_family, size,
                                weight, text, n).0.ceil() as i32;
                            if h <= avail { lines = n; }
                        }
                        lines
                    };
                    let sample = match &modal.kind {
                        ModalKind::KeyboardLayout =>
                            format!("Sample row: {}", kb_sample_row(&option.value)),
                        ModalKind::Timezone => {
                            let key = format!("tz:{}", option.value);
                            if let Some(v) = self.sample_cache.get(&key) {
                                v.clone()
                            } else {
                                let v = std::process::Command::new("date")
                                    .arg("+%a %d %b %Y, %H:%M (UTC%z)")
                                    .env("TZ", &option.value).output()
                                    .map(|o| format!("Now there: {}",
                                        String::from_utf8_lossy(&o.stdout).trim()))
                                    .unwrap_or_default();
                                self.sample_cache.insert(key, v.clone());
                                v
                            }
                        }
                        ModalKind::Locale => {
                            let loc = option.value.clone();
                            format!("Preview: {}", self.locale_sample(&loc))
                        }
                        _ => String::new(),
                    };
                    let body_label = if !show_caption
                        && option.value == modal.current {
                        format!("{} (current)", option.label)
                    } else {
                        option.label.clone()
                    };
                    // v0.0.245: when label+sample+detail
                    // cannot all fit the body at heading
                    // size (the body yielded height to the
                    // stacked footer hint), the label steps
                    // down one type role (heading ->
                    // font_size) before the detail ever
                    // ellipsises. Measured, token sizes
                    // only; fits-at-heading cases (default,
                    // wide) are unchanged.
                    let measure = |text: &str, size: f64,
                                   weight: markhor_render::Weight| {
                        if text.is_empty() { 0 } else {
                            markhor_render::wrapped_text_height(ctx,
                                body.2 as f64, &m.font_family, size,
                                weight, text, 0).0.ceil() as i32
                        }
                    };
                    let rest_h = measure(&sample, m.font_size,
                            markhor_render::Weight::Normal)
                        + measure(&option.detail, m.small_font_size,
                            markhor_render::Weight::Normal)
                        + 2 * m.spacing_sm;
                    let stepped = measure(&body_label,
                            m.heading_font_size,
                            markhor_render::Weight::Semibold)
                        + rest_h > body.3
                        && m.font_size < m.heading_font_size;
                    let label_size = if stepped {
                        m.font_size
                    } else {
                        m.heading_font_size
                    };
                    // Stepped-down previews also tighten
                    // block gaps one spacing token.
                    let block_gap = if stepped {
                        m.spacing_xs
                    } else {
                        m.spacing_sm
                    };
                    let label_lines = fit_lines(&body_label,
                        label_size, markhor_render::Weight::Semibold,
                        3, body.3);
                    let label_h = markhor_render::draw_text_multiline(ctx,
                        body.0 as f64, body.1 as f64, body.2 as f64,
                        &m.font_family, label_size,
                        markhor_render::Weight::Semibold,
                        t.colors.c(&t.colors.text), &body_label,
                        label_lines, false).ceil() as i32;
                    let mut ly = body.1 + label_h + block_gap;
                    if matches!(modal.kind, ModalKind::DisplayMode(_)) {
                        if let Some((a, b)) = option.value.split_once('x') {
                            let (mw, mh) = (a.parse::<f64>().unwrap_or(16.0),
                                            b.parse::<f64>().unwrap_or(9.0));
                            let avail_h = (body_bottom - ly
                                - m.spacing_md).max(0) as f64;
                            let scale = ((body.2 - 16) as f64 / mw.max(1.0))
                                .min(110.0 / mh.max(1.0))
                                .min(avail_h / mh.max(1.0));
                            let (rw, rh) = (mw * scale, mh * scale);
                            markhor_render::fill_rounded(ctx, body.0 as f64,
                                ly as f64, rw, rh, m.radius_sm,
                                t.colors.c(&t.colors.accent).with_alpha(0.8));
                            ly += rh as i32 + m.spacing_md;
                        }
                    }
                    let mut sample_h = 0;
                    if !sample.is_empty() && ly < body_bottom {
                        let lines = fit_lines(&sample, m.font_size,
                            markhor_render::Weight::Normal, 4,
                            body_bottom - ly);
                        sample_h = markhor_render::draw_text_multiline(ctx,
                            body.0 as f64, ly as f64, body.2 as f64,
                            &m.font_family, m.font_size,
                            markhor_render::Weight::Normal,
                            t.colors.c(&t.colors.text), &sample, lines,
                            false).ceil() as i32;
                        ly += sample_h + block_gap;
                    }
                    // Body detail only when it fits in
                    // full above the caption; otherwise the
                    // measured caption below carries it (no
                    // ellipsised duplicate, no overprint).
                    let mut detail_h = 0;
                    if !option.detail.is_empty() && ly < body_bottom {
                        let (need_h, _lines, _trunc) =
                            markhor_render::wrapped_text_height(ctx,
                                body.2 as f64, &m.font_family,
                                m.small_font_size,
                                markhor_render::Weight::Normal,
                                &option.detail, 0);
                        if ly + need_h.ceil() as i32 <= body_bottom {
                            detail_h = markhor_render::draw_text_multiline(
                                ctx, body.0 as f64, ly as f64,
                                body.2 as f64, &m.font_family,
                                m.small_font_size,
                                markhor_render::Weight::Normal,
                                t.colors.c(&t.colors.text_secondary),
                                &option.detail, 0, false).ceil() as i32;
                            ly += detail_h;
                        } else if !show_caption {
                            // No caption to carry it: draw
                            // the lines that fit (ellipsis
                            // only in this extreme).
                            let lines = fit_lines(&option.detail,
                                m.small_font_size,
                                markhor_render::Weight::Normal, 8,
                                body_bottom - ly);
                            detail_h = markhor_render::draw_text_multiline(
                                ctx, body.0 as f64, ly as f64,
                                body.2 as f64, &m.font_family,
                                m.small_font_size,
                                markhor_render::Weight::Normal,
                                t.colors.c(&t.colors.text_secondary),
                                &option.detail, lines, false)
                                .ceil() as i32;
                            ly += detail_h;
                        }
                    }
                    let end_off = (ly - body.1).min(body.3);
                    self.modal_log(format!(
                        "SETTINGS_MODAL_PREVIEW kind={} w={} preview_w={} body_h={} label_h={} sample_h={} detail_h={} caption_h={} caption_detail_h={} gap={} row_h={} end_off={}",
                        modal.kind.log_id(), self.w, rect.2, body.3,
                        label_h, sample_h, detail_h, caption_h,
                        cap_detail_h, m.spacing_sm, m.card_row_height,
                        end_off));
                }
            }
        }
        // Caption: highlighted label + detail, drawn
        // at the measured heights reserved above.
        let cap_y = rect.1 + rect.3 - pad - caption_h;
        if show_caption {
        markhor_render::draw_text_multiline(ctx, x as f64, cap_y as f64,
            w as f64, &m.font_family, m.font_size,
            markhor_render::Weight::Semibold,
            t.colors.c(&t.colors.text), &cap_label, 2, false);
        if !cap_detail.is_empty() {
            markhor_render::draw_text_multiline(ctx, x as f64,
                (cap_y + cap_label_h + m.spacing_xs) as f64, w as f64,
                &m.font_family, m.small_font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary), &cap_detail,
                cap_detail_lines, false);
        }
        }
    }

    // ---- v0.0.214 host-system dispatch ----
    // Every host action logs SETTINGS_ACTION with its
    // outcome status (never a password: field values
    // are not part of action strings) and bumps
    // host_epoch so the page repaints with fresh host
    // state. Failures keep the backend's error text.

    fn host_done(&mut self, action: &str) {
        self.host_epoch = self.host_epoch.wrapping_add(1);
        let line = format!("SETTINGS_ACTION action={} status={:?}",
            action, self.status);
        self.host_log(line);
        self.theme.poll();
        self.draw();
    }

    fn host_result(&mut self, what: &str, r: Result<String, String>) {
        // v0.0.228: friendly primary status; raw argv/
        // stderr is secondary detail for Copy Status.
        match r {
            Ok(out) if out.is_empty() => {
                self.status = format!("{} done", what);
                self.status_detail.clear();
            }
            Ok(out) => {
                let first = out.lines().next().unwrap_or("")
                    .chars().take(140).collect::<String>();
                // Backend chatter that is really argv/path
                // noise stays detail-only.
                if first.contains("/dev/") || first.contains("pkexec") {
                    self.status = format!("{} done", what);
                    self.status_detail = out;
                } else {
                    self.status = format!("{}: {}", what, first);
                    self.status_detail.clear();
                }
            }
            Err(e) => {
                self.status = markhor_core::names::error_friendly(what, &e);
                self.status_detail = e;
            }
        }
    }

    fn bt_name_for(&mut self, mac: &str) -> String {
        if let Some(d) = self.host_snap.as_ref()
            .and_then(|s| s.bt_devs.iter().find(|d| d.mac == mac))
        {
            return d.name.clone();
        }
        self.bt_list_cached().iter()
            .find(|d| d.mac == mac)
            .map(|d| d.name.clone())
            .unwrap_or_else(|| "Bluetooth device".into())
    }

    fn disk_name_for(&mut self, dev: &str) -> String {
        if let Some(d) = self.host_snap.as_ref()
            .and_then(|s| s.disks.iter()
                .find(|d| format!("/dev/{}", d.name) == dev))
        {
            return disk_friendly_label(d);
        }
        self.disks_cached().iter()
            .find(|d| format!("/dev/{}", d.name) == dev)
            .map(|d| disk_friendly_label(d))
            .unwrap_or_else(|| dev.trim_start_matches("/dev/").to_string())
    }

    fn host_dispatch(&mut self, action: &str) {
        // v0.0.231: host actions run on a worker
        // thread (host_async) so auth prompts and slow
        // backends never freeze Settings; completion
        // lands in host_tick/host_poll. Local state
        // changes (confirm arm/cancel, selection,
        // terminal spawns) stay synchronous.
        fn cfg_write(file: &str, key: &str, value: serde_json::Value) {
            let path = markhor_core::config_file(file);
            let mut cur = markhor_core::read_toml_json(&path);
            if !cur.is_object() {
                cur = serde_json::json!({});
            }
            cur[key] = value;
            let _ = markhor_core::write_toml_json(&path, &cur);
        }
        if let Some(field) = action.strip_prefix("host-field:") {
            self.host_focus = match field {
                "wifi-pw" => Some("wifi-pw"),
                "new-user" => Some("new-user"),
                "disk-label" => Some("disk-label"),
                "luks-pw" => Some("luks-pw"),
                "full-name" => Some("full-name"),
                "hotspot-ssid" => Some("hotspot-ssid"),
                "hotspot-pw" => Some("hotspot-pw"),
                "proxy-host" => Some("proxy-host"),
                "proxy-port" => Some("proxy-port"),
                "printer-name" => Some("printer-name"),
                "printer-uri" => Some("printer-uri"),
                "login-greeting" => Some("login-greeting"),
                _ => Some("manual-time"),
            };
            self.focus_search = false;
            self.host_epoch = self.host_epoch.wrapping_add(1);
            self.draw();
            return;
        }
        if action.starts_with("hslider:") {
            self.status = "Drag the slider to set the value".into();
            self.host_done(action);
            return;
        }
        let rest = action.strip_prefix("host:").unwrap_or(action).to_string();
        let rest = rest.as_str();
        if rest == "confirm-cancel" {
            self.confirm_action = None;
            self.status = "Cancelled — nothing changed".into();
            self.host_done(action);
            return;
        }
        if rest == "confirm" {
            let pending = self.confirm_action.take().unwrap_or_default();
            self.host_execute_confirmed(&pending);
            self.host_done(action);
            return;
        }
        if let Some(spec) = rest.strip_prefix("trackpad-choice:") {
            let mut parts = spec.splitn(2, ':');
            let key = parts.next().unwrap_or("").to_string();
            let value = parts.next().unwrap_or("").to_string();
            let found = markhor_core::trackpad::CHOICES.iter()
                .find(|(k, _, _, _)| *k == key);
            match found {
                Some((_, label, prop, _))
                    if markhor_core::trackpad::choice_valid(&key, &value) =>
                {
                    let (label, prop) = (*label, *prop);
                    let values: Vec<String> =
                        markhor_core::trackpad::choice_values(&key, &value)
                            .unwrap().iter().map(|v| v.to_string()).collect();
                    let what = format!("{}: {}", label, value);
                    self.host_async(action, &what, Some("mouse"), None,
                        move || {
                            let pointers = run_cmd("xinput", &["list"])
                                .map(|o| parse_xinput_pointers(&o))
                                .unwrap_or_default();
                            if pointers.is_empty() {
                                return Err("no pointer devices reported".into());
                            }
                            let mut applied = 0usize;
                            let mut last: Result<String, String> =
                                Err("no device accepted the property".into());
                            for (id, _) in &pointers {
                                let mut args = vec!["set-prop", id.as_str(), prop];
                                args.extend(values.iter().map(|v| v.as_str()));
                                let r = run_cmd("xinput", &args);
                                if r.is_ok() { applied += 1; }
                                last = r;
                            }
                            if applied > 0 {
                                cfg_write("mouse.toml", &key,
                                    serde_json::json!(value));
                                Ok(format!("{} set to {} on {} device(s)",
                                    label, value, applied))
                            } else { last }
                        });
                }
                _ => self.status = "Unknown trackpad choice".into(),
            }
            return;
        }
        if let Some(key) = rest.strip_prefix("trackpad-toggle:") {
            let key = key.to_string();
            let found = markhor_core::trackpad::TOGGLES.iter()
                .find(|(k, _, _)| *k == key);
            match found {
                Some((_, label, prop)) => {
                    let (label, prop) = (*label, *prop);
                    let cur = self.host_snap.as_ref()
                        .and_then(|s| s.trackpad_toggles.get(&key).copied())
                        .unwrap_or(false);
                    let what = format!("{} {}", label,
                        if cur { "off" } else { "on" });
                    self.host_async(action, &what, Some("mouse"), None,
                        move || {
                            let pointers = run_cmd("xinput", &["list"])
                                .map(|o| parse_xinput_pointers(&o))
                                .unwrap_or_default();
                            if pointers.is_empty() {
                                return Err("no pointer devices reported".into());
                            }
                            let val = if cur { "0" } else { "1" };
                            let mut applied = 0usize;
                            let mut last: Result<String, String> =
                                Err("no device accepted the property".into());
                            for (id, _) in &pointers {
                                let r = run_cmd("xinput",
                                    &["set-prop", id, prop, val]);
                                if r.is_ok() { applied += 1; }
                                last = r;
                            }
                            if applied > 0 {
                                cfg_write("mouse.toml", &key,
                                    serde_json::json!(!cur));
                                Ok(format!("{} {} on {} device(s)",
                                    label, if cur { "off" } else { "on" },
                                    applied))
                            } else { last }
                        });
                }
                None => self.status = "Unknown trackpad setting".into(),
            }
            return;
        }
        match rest {
            "wifi-toggle" => {
                self.host_async(action, "Wi-Fi power", Some("network"), None, move || {
                    let on = run_cmd("nmcli", &["radio", "wifi"]).ok()
                        .map(|o| o.contains("enabled"))
                        .or_else(|| run_cmd("rfkill", &["list", "wifi"]).ok()
                            .map(|o| !o.contains("Soft blocked: yes")))
                        .unwrap_or(false);
                    markhor_core::wifi_set_enabled(!on)
                        .map(|_| if on { "off".into() } else { "on".into() })
                });
            }
            "wifi-disconnect" => {
                self.host_async(action, "Wi-Fi disconnect", Some("network"), None,
                    move || markhor_core::wifi_disconnect());
            }
            "wifi-connect" => {
                let ssid = if self.wifi_sel.is_empty() {
                    self.wifi_list_cached().first()
                        .map(|n| n.ssid.clone()).unwrap_or_default()
                } else { self.wifi_sel.clone() };
                if ssid.is_empty() {
                    self.status = "No Wi-Fi network selected".into();
                } else {
                    // Password moves into the job closure;
                    // the field clears now, never logged.
                    let pw = std::mem::take(&mut self.wifi_pw);
                    self.wifi_pw_c = 0;
                    let what = format!("Join {}", ssid);
                    self.host_async(action, &what, Some("network"), None, move || {
                        markhor_core::wifi_connect(&ssid,
                            if pw.is_empty() { None } else { Some(pw.as_str()) })
                    });
                }
            }
            "bt-toggle" => {
                let on = self.host_snap.as_ref()
                    .and_then(|s| s.bt_powered).unwrap_or(false);
                self.host_async(action,
                    if on { "Bluetooth off" } else { "Bluetooth on" },
                    Some("bluetooth"), None,
                    move || markhor_core::bt_set_power(!on));
            }
            "bt-scan" => {
                self.host_async(action, "Scan for Bluetooth devices",
                    Some("bluetooth"), None,
                    move || markhor_core::bt_scan(8)
                        .map(|_| "scan complete — found devices are listed".into()));
            }
            "bt-discoverable" => {
                let on = self.host_snap.as_ref()
                    .and_then(|s| s.bt_discoverable).unwrap_or(false);
                self.host_async(action,
                    if on { "Discoverable off" } else { "Discoverable on" },
                    Some("bluetooth"), None,
                    move || markhor_core::bt_set_discoverable(!on));
            }
            "bt-pairable" => {
                let on = self.host_snap.as_ref()
                    .and_then(|s| s.bt_pairable).unwrap_or(false);
                self.host_async(action,
                    if on { "New pairings off" } else { "New pairings on" },
                    Some("bluetooth"), None,
                    move || markhor_core::bt_set_pairable(!on));
            }
            "mute-toggle" => {
                let on = self.host_snap.as_ref()
                    .map(|s| s.snd_muted).unwrap_or(false);
                self.host_async(action,
                    if on { "Unmute" } else { "Mute" },
                    Some("sound"), None,
                    move || markhor_core::sound_set_mute(!on));
            }
            "input-mute-toggle" => {
                let on = self.host_snap.as_ref()
                    .map(|s| s.in_muted).unwrap_or(false);
                self.host_async(action,
                    if on { "Unmute microphone" } else { "Mute microphone" },
                    Some("sound"), None,
                    move || markhor_core::sound_set_input_mute(!on));
            }
            "alert-play" => {
                let alert = markhor_core::read_toml_json(
                    &markhor_core::config_file("sound.toml"))
                    .get("alert_sound").and_then(|v| v.as_str())
                    .unwrap_or("").to_string();
                self.host_async(action, "Play alert sound", None, None,
                    move || {
                        let name = if alert.is_empty() {
                            "bell.oga".to_string()
                        } else { alert };
                        if name.contains('/') {
                            return Err("invalid alert sound name".into());
                        }
                        let home = std::env::var("HOME")
                            .unwrap_or_default();
                        let path = [
                            format!("/usr/share/sounds/freedesktop/stereo/{}", name),
                            format!("{}/.local/share/sounds/freedesktop/stereo/{}", home, name),
                        ].into_iter()
                            .find(|p| std::path::Path::new(p).exists())
                            .unwrap_or_default();
                        if path.is_empty() {
                            return Err(format!(
                                "alert sound {} is not installed", name));
                        }
                        run_cmd("paplay", &[&path])
                            .map(|_| format!("played {}", name))
                    });
            }
            "ntp-toggle" => {
                self.host_async(action, "Automatic time", Some("date-time"), None,
                    move || {
                        let on = run_cmd("timedatectl",
                            &["show", "-p", "NTP", "--value"])
                            .map(|o| o.trim() == "yes").unwrap_or(false);
                        timedatectl_run(&["set-ntp",
                            if on { "false" } else { "true" }])
                            .map(|_| if on { "off".into() }
                                 else { "on".into() })
                    });
            }
            "set-time" => {
                let v = self.manual_time.trim().to_string();
                let valid = v.len() >= 16 && v.chars()
                    .all(|c| c.is_ascii_digit()
                        || matches!(c, '-' | ':' | ' '));
                if !valid {
                    self.status =
                        "Enter a date and time, e.g. 2026-12-16 21:30".into();
                } else {
                    self.host_async(action, "Set time manually", Some("date-time"), None,
                        move || timedatectl_run(&["set-time", &v]));
                }
            }
            "disp-keep" => {
                if let Some(disp) = self.disp_confirm.take() {
                    for (key, value) in &disp.save {
                        self.cfg_set("display.toml", key, value.clone());
                    }
                    self.status = format!(
                        "{} kept (saved for login)", disp.label);
                    self.snap_request("displays", true);
                }
            }
            "disp-revert" => {
                if let Some(disp) = self.disp_confirm.take() {
                    let args = disp.revert_args.clone();
                    let label = disp.revert_label.clone();
                    self.host_async(action, "Revert display",
                        Some("displays"), None, move || {
                            run_cmd("xrandr",
                                &args.iter().map(|s| s.as_str())
                                    .collect::<Vec<_>>())
                                .map(|_| label)
                        });
                }
            }
            "partition-info" => {
                // v0.0.233: no GNOME Disks (GTK) hand-off.
                // Storage page does label/check/resize/
                // format/LUKS itself; creating partitions
                // is honestly not offered here.
                self.status = "Partition creation is not offered in \
                    Settings — this page labels, checks, resizes, \
                    formats and unlocks volumes; use fdisk in a \
                    terminal with admin rights to repartition".into();
            }
            "trash-empty" => {
                self.confirm_action = Some("trash-empty".into());
                self.confirm_label = "empty the Trash permanently".into();
                self.status = "Confirm emptying the Trash".into();
            }
            "trim-run" => {
                self.confirm_action = Some("trim-run".into());
                self.confirm_label =
                    "run TRIM on mounted SSD filesystems now \
                     (administrator authentication)".into();
                self.status = "Confirm running TRIM".into();
            }
            "open-cache" => {
                let cache = format!("{}/.cache",
                    std::env::var("HOME").unwrap_or_default());
                let r = std::process::Command::new("xdg-open").arg(&cache)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null()).spawn()
                    .map(|_| cache.clone()).map_err(|e| e.to_string());
                self.host_result("Open cache folder", r);
            }
            "disk-label-apply" => {
                let dev = self.storage_sel.clone();
                let label = self.disk_label.trim().to_string();
                let row = self.host_snap.as_ref()
                    .and_then(|s| s.disks.iter()
                        .find(|d| format!("/dev/{}", d.name) == dev)
                        .cloned());
                match row {
                    None => {
                        self.status =
                            "Select a volume's Details first".into();
                    }
                    Some(d) if !valid_volume_label(&d.fstype, &label) => {
                        self.status = format!(
                            "Label must be 1–{} characters, no slash",
                            match d.fstype.as_str() {
                                "vfat" => 11, "xfs" => 12,
                                "ext2" | "ext3" | "ext4" => 16,
                                _ => 32,
                            });
                    }
                    Some(d) => {
                        if label_tool_argv(&d.fstype, &dev, &label,
                            &|c| cmd_exists(c)).is_none()
                        {
                            self.status = format!(
                                "Renaming a {} label is not available \
                                 on this machine (label tool missing)",
                                markhor_core::names::fstype_friendly(&d.fstype));
                        } else {
                            let name = disk_friendly_label(&d);
                            self.confirm_action = Some(format!(
                                "disk-label:{}:{}:{}", dev, d.fstype, label));
                            self.confirm_label = format!(
                                "rename {} to “{}” (administrator \
                                 authentication)", name, label);
                            self.status = format!(
                                "Confirm renaming {} to “{}”", name, label);
                        }
                    }
                }
            }
            "luks-unlock" => {
                let dev = self.storage_sel.clone();
                if dev.is_empty() {
                    self.status = "Select the encrypted volume first".into();
                } else if self.luks_pw.is_empty() {
                    self.status = "Enter the LUKS passphrase first".into();
                } else {
                    // Passphrase moves into the job, field
                    // clears now; stdin only, never logged.
                    let pw = std::mem::take(&mut self.luks_pw);
                    self.luks_pw_c = 0;
                    let name = self.disk_name_for(&dev);
                    let what = format!("Unlock {}", name);
                    self.host_async(action, &what, Some("storage"), None,
                        move || {
                            if !cmd_exists("udisksctl") {
                                return Err("disk service (udisks2) is \
                                    not available on this machine".into());
                            }
                            run_cmd_stdin("udisksctl",
                                &["unlock", "-b", &dev,
                                  "--key-file", "/dev/stdin",
                                  "--no-user-interaction"],
                                &pw)
                                .map(|_| "unlocked — the decrypted \
                                          volume appears in the list".into())
                        });
                }
            }
            "user-add" => {
                let name = self.new_user.trim().to_string();
                let valid = !name.is_empty() && name.len() <= 32
                    && name.chars().next()
                        .map(|c| c.is_ascii_lowercase() || c == '_')
                        .unwrap_or(false)
                    && name.chars().all(|c| c.is_ascii_lowercase()
                        || c.is_ascii_digit() || matches!(c, '_' | '-'));
                if !valid {
                    self.status = "User name must be lowercase \
                        letters/digits/_/- starting with a letter".into();
                } else {
                    let r = spawn_terminal(&["pkexec".into(),
                        "useradd".into(), "-m".into(), name.clone()]);
                    if r.is_ok() {
                        self.new_user.clear();
                        self.new_user_c = 0;
                    }
                    self.host_result(&format!(
                        "Add user {} (administrator prompt in terminal; \
                         then set its password with the Password button)",
                        name), r);
                }
            }
            "printer-add" => {
                // v0.0.233: own Printers page only; the
                // GTK system-config-printer hand-off is
                // gone. Add via the lpadmin fields above.
                self.status = "Add the printer with the name +                     address fields on this page (driverless IPP)".into();
            }
            // ---- v0.0.232 wave 2 ----
            "wifi-rescan" => {
                self.host_async(action, "Rescan Wi-Fi",
                    Some("network"), None, move || {
                        run_cmd("nmcli", &["device", "wifi", "rescan"])
                            .map(|_| "scan complete".into())
                    });
            }
            "hotspot-start" => {
                let ssid = self.hotspot_ssid.trim().to_string();
                let pw = std::mem::take(&mut self.hotspot_pw);
                self.hotspot_pw_c = 0;
                if ssid.is_empty() || ssid.chars().count() > 32 {
                    self.status = "Enter a hotspot name (1–32 characters)"
                        .into();
                } else if pw.chars().count() < 8 {
                    self.status =
                        "Hotspot password must be at least 8 characters"
                            .into();
                } else {
                    self.host_async(action, "Start hotspot",
                        Some("network"), None, move || {
                            // Password is an nmcli argv (its only
                            // interface); never logged by Settings.
                            run_cmd("nmcli", &["device", "wifi", "hotspot",
                                "ssid", &ssid, "password", &pw])
                                .map(|_| format!(
                                    "hotspot “{}” is on", ssid))
                        });
                }
            }
            "hotspot-stop" => {
                let uuid = self.host_snap.as_ref().and_then(|s| {
                    s.conns.iter().find(|c| c.active
                        && c.name == s.hotspot_active)
                        .map(|c| c.uuid.clone())
                }).unwrap_or_default();
                if uuid.is_empty() {
                    self.status = "No hotspot is running".into();
                } else {
                    self.host_async(action, "Stop hotspot",
                        Some("network"), None, move || {
                            run_cmd("nmcli",
                                &["connection", "down", &uuid])
                                .map(|_| "hotspot off".into())
                        });
                }
            }
            "proxy-apply" => {
                let host = self.proxy_host.trim().to_string();
                let port = self.proxy_port.trim().to_string();
                let port_n: i64 = port.parse().unwrap_or(0);
                if host.is_empty()
                    || host.chars().any(|c| c.is_whitespace())
                    || host.contains('@') || host.contains("://")
                {
                    self.status = "Enter a proxy host name only \
                        (no spaces, scheme, or credentials)".into();
                } else if !(1..=65535).contains(&port_n) {
                    self.status = "Proxy port must be 1–65535".into();
                } else {
                    self.host_async(action, "Proxy settings",
                        Some("network"), None, move || {
                            run_cmd("gsettings", &["set",
                                "org.gnome.system.proxy.http",
                                "host", &host])?;
                            run_cmd("gsettings", &["set",
                                "org.gnome.system.proxy.http",
                                "port", &port])?;
                            run_cmd("gsettings", &["set",
                                "org.gnome.system.proxy.https",
                                "host", &host])?;
                            run_cmd("gsettings", &["set",
                                "org.gnome.system.proxy.https",
                                "port", &port])?;
                            // Apply means manual (S14-101):
                            // host/port under mode=none did
                            // nothing at all.
                            run_cmd("gsettings", &["set",
                                "org.gnome.system.proxy",
                                "mode", "manual"])?;
                            Ok(format!("manual proxy {}:{} saved",
                                host, port))
                        });
                }
            }
            "user-avatar" => {
                self.open_avatar_panel();
            }
            "user-avatar-remove" => {
                let face = std::path::PathBuf::from(
                    std::env::var("HOME").unwrap_or_default())
                    .join(".face");
                match std::fs::remove_file(&face) {
                    Ok(()) => {
                        self.status =
                            "Picture removed (initials shown)".into();
                        self.snap_request("users", true);
                    }
                    Err(e) => {
                        self.status =
                            format!("Could not remove picture: {}", e);
                    }
                }
            }
            "user-fullname" => {
                let name = self.full_name.trim().to_string();
                let target = if self.user_sel.is_empty() {
                    std::env::var("USER").unwrap_or_default()
                } else { self.user_sel.clone() };
                let cur = std::env::var("USER").unwrap_or_default();
                if !valid_full_name(&name) {
                    self.status = "Full name must be 1–64 characters, \
                        no colon or comma".into();
                } else if target == cur {
                    let r = spawn_terminal(&["chfn".into(),
                        "-f".into(), name.clone()]);
                    self.host_result(&format!(
                        "Full name for {} (password may be asked in \
                         the terminal)", target), r);
                    self.snap_request("users", true);
                } else {
                    let what = format!("Full name for {}", target);
                    self.host_async(action, &what, Some("users"), None,
                        move || pkexec_run(&["usermod", "-c", &name,
                            &target])
                            .map(|_| format!(
                                "full name set to “{}”", name)));
                }
            }
            "autologin-toggle" | "guest-toggle" => {
                let cur = std::env::var("USER").unwrap_or_default();
                let snap = self.host_snap.clone();
                let (auto_user, guest) = snap.as_ref().map(|s| (
                    s.autologin_user.clone(),
                    s.guest_on.unwrap_or(true)))
                    .unwrap_or_default();
                let (new_auto, new_guest) = if rest == "autologin-toggle" {
                    (if auto_user == cur { String::new() }
                     else { cur.clone() }, guest)
                } else {
                    (auto_user.clone(), !guest)
                };
                let what = if rest == "autologin-toggle" {
                    if new_auto.is_empty() {
                        "Automatic login off".to_string()
                    } else {
                        format!("Automatic login as {}", new_auto)
                    }
                } else if new_guest {
                    "Guest session allowed".to_string()
                } else {
                    "Guest session off".to_string()
                };
                self.host_async(action, &what, Some("users"), None,
                    move || write_lightdm_dropin(&new_auto, new_guest));
            }
            "dt-now" => {
                self.dt_sel = self.host_snap.as_ref()
                    .and_then(|s| s.dt_parts);
                self.status = "Picker reset to now".into();
            }
            "set-time-picker" => {
                match self.dt_sel {
                    Some((y, mo, d, h, mi)) => {
                        let arg = dt_arg(y, mo, d, h, mi);
                        self.host_async(action, "Set date and time",
                            Some("date-time"), None, move || {
                                timedatectl_run(&["set-time", &arg])
                                    .map(|_| format!("clock set to {}",
                                        arg))
                            });
                    }
                    None => {
                        self.status = "Pick a date first".into();
                    }
                }
            }
            "printer-add-lpadmin" => {
                let name = self.printer_name.trim().to_string();
                let uri = self.printer_uri.trim().to_string();
                let scheme_ok = ["ipp://", "ipps://", "socket://",
                    "usb://", "lpd://", "http://", "https://"]
                    .iter().any(|p| uri.starts_with(p));
                if !valid_queue_name(&name) {
                    self.status = "Printer name: letters, digits, \
                        _ - . only".into();
                } else if !scheme_ok {
                    self.status = "Printer address must start with \
                        ipp://, socket://, usb:// or lpd://".into();
                } else {
                    let what = format!("Add printer {}", name);
                    self.host_async(action, &what, Some("printers"),
                        None, move || {
                            pkexec_run(&["lpadmin", "-p", &name, "-E",
                                "-v", &uri, "-m", "everywhere"])
                                .map(|_| format!(
                                    "printer {} added (driverless)",
                                    name))
                        });
                }
            }
            "low-power-auto" => {
                let cur = markhor_core::read_toml_json(
                    &markhor_core::config_file("battery.toml"))
                    .get("low_power_auto").and_then(|v| v.as_bool())
                    .unwrap_or(false);
                self.cfg_set("battery.toml", "low_power_auto",
                    serde_json::json!(!cur));
                self.status = format!(
                    "Low Power Mode automatically {} (markhor-session \
                     watcher reads battery.toml live)",
                    if !cur { "on" } else { "off" });
            }
            "natural-scroll" | "tapping" => {
                let (prop, key, label) = if rest == "natural-scroll" {
                    ("libinput Natural Scrolling Enabled",
                     "natural_scrolling", "Natural scrolling")
                } else {
                    ("libinput Tapping Enabled", "tapping",
                     "Tap to click")
                };
                let cur = self.host_snap.as_ref().and_then(|s|
                    if key == "natural_scrolling" {
                        s.natural_scrolling
                    } else { s.tapping }).unwrap_or(false);
                let what = format!("{} {}", label,
                    if cur { "off" } else { "on" });
                self.host_async(action, &what, Some("mouse"), None,
                    move || {
                        let pointers = run_cmd("xinput", &["list"])
                            .map(|o| parse_xinput_pointers(&o))
                            .unwrap_or_default();
                        if pointers.is_empty() {
                            return Err(
                                "no pointer devices reported".into());
                        }
                        let val = if cur { "0" } else { "1" };
                        let mut applied = 0usize;
                        let mut last: Result<String, String> = Err(
                            "no device accepted the property".into());
                        for (id, _) in &pointers {
                            let r = run_cmd("xinput",
                                &["set-prop", id, prop, val]);
                            if r.is_ok() { applied += 1; }
                            last = r;
                        }
                        if applied > 0 {
                            cfg_write("mouse.toml", key,
                                serde_json::json!(!cur));
                            Ok(format!("{} {} on {} device(s)",
                                label, if cur { "off" } else { "on" },
                                applied))
                        } else { last }
                    });
            }
            "dbl-test" => {
                let now = std::time::Instant::now();
                let limit = self.theme.metrics.double_click_ms as u128;
                match self.dbl_last {
                    Some(prev) if now.duration_since(prev)
                        .as_millis() <= limit =>
                    {
                        self.dbl_result = format!(
                            "Double-click recognised ({} ms apart, \
                             interval {} ms).",
                            now.duration_since(prev).as_millis(), limit);
                        self.dbl_last = None;
                    }
                    Some(prev) => {
                        self.dbl_result = format!(
                            "Too slow: {} ms apart (interval {} ms) — \
                             widen the interval or click faster.",
                            now.duration_since(prev).as_millis(), limit);
                        self.dbl_last = Some(now);
                    }
                    None => {
                        self.dbl_result =
                            "First click — click again quickly.".into();
                        self.dbl_last = Some(now);
                    }
                }
                self.status = self.dbl_result.clone();
            }
            "notif-history-clear" => {
                self.confirm_action =
                    Some("notif-history-clear".into());
                self.confirm_label =
                    "clear the local notification history".into();
                self.status = "Confirm clearing notification history"
                    .into();
            }
            "notif-test" => {
                self.host_async(action, "Test notification", None, None,
                    move || {
                        if cmd_exists("notify-send") {
                            run_cmd("notify-send",
                                &["Markhor", "Test notification"])
                                .map(|_| "test notification sent".into())
                        } else {
                            Err("notify-send is not installed".into())
                        }
                    });
            }
            "saver-preview" => {
                let r = std::process::Command::new("markhor-saver")
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null()).spawn()
                    .map(|_| "screen saver preview started".to_string())
                    .map_err(|e| e.to_string());
                self.host_result("Screen saver preview", r);
            }
            "lock-now" => {
                let r = std::process::Command::new("markhor-lock")
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null()).spawn()
                    .map(|_| "locking now".to_string())
                    .map_err(|e| e.to_string());
                self.host_result("Lock now", r);
            }
            _ => {
                self.host_dispatch_prefixed(action, rest, cfg_write);
            }
        }
        // v0.0.231: a confirm armed while scrolled
        // down must not hide Confirm/Cancel above the
        // fold (found by the v231 proof screenshot).
        if self.confirm_action.is_some() {
            self.content_scroll = 0;
        }
        self.host_done(action);
    }

    fn host_dispatch_prefixed(
        &mut self, action: &str, rest: &str,
        cfg_write: fn(&str, &str, serde_json::Value),
    ) {
        if let Some(ssid) = rest.strip_prefix("wifi-sel:") {
            self.wifi_sel = ssid.to_string();
            self.status = format!(
                "Selected {} — enter its password and Connect", ssid);
        } else if let Some(mac) = rest.strip_prefix("bt-connect:") {
            let name = self.bt_name_for(mac);
            let mac = mac.to_string();
            self.host_async(action, &format!("Connect {}", name),
                Some("bluetooth"), None,
                move || markhor_core::bt_connect(&mac));
        } else if let Some(mac) = rest.strip_prefix("bt-disconnect:") {
            let name = self.bt_name_for(mac);
            let mac = mac.to_string();
            self.host_async(action, &format!("Disconnect {}", name),
                Some("bluetooth"), None,
                move || markhor_core::bt_disconnect(&mac));
        } else if let Some(mac) = rest.strip_prefix("bt-pair:") {
            let name = self.bt_name_for(mac);
            let mac = mac.to_string();
            self.host_async(action, &format!("Pair {}", name),
                Some("bluetooth"), None,
                move || markhor_core::bt_pair(&mac)
                    .and_then(|o| markhor_core::bt_set_trusted(&mac, true)
                        .map(|_| o)));
        } else if let Some(mac) = rest.strip_prefix("bt-trust:") {
            let dev = self.host_snap.as_ref()
                .and_then(|s| s.bt_devs.iter()
                    .find(|d| d.mac == mac).cloned());
            let (name, trusted) = dev
                .map(|d| (d.name, d.trusted))
                .unwrap_or_else(|| ("Bluetooth device".into(), false));
            let mac = mac.to_string();
            self.host_async(action,
                &format!("{} {}", if trusted { "Untrust" } else { "Trust" },
                    name),
                Some("bluetooth"), None,
                move || markhor_core::bt_set_trusted(&mac, !trusted));
        } else if let Some(mac) = rest.strip_prefix("bt-forget:") {
            let name = self.bt_name_for(mac);
            self.confirm_action = Some(format!("bt-forget:{}", mac));
            self.confirm_label = format!(
                "forget {} (pairing is removed)", name);
            self.status = format!("Confirm forgetting {}", name);
        } else if let Some(sink) = rest.strip_prefix("sink:") {
            let desc = self.host_snap.as_ref()
                .and_then(|s| s.sinks.iter()
                    .find(|d| d.name == sink).map(|d| d.desc.clone()));
            match desc {
                Some(desc) => {
                    let sink = sink.to_string();
                    self.host_async(action,
                        &format!("Output device {}", desc),
                        Some("sound"), None,
                        move || markhor_core::sound_set_sink(&sink));
                }
                None => {
                    self.status = format!(
                        "Output device {} no longer present",
                        markhor_core::names::sink_friendly_name(sink));
                }
            }
        } else if let Some(source) = rest.strip_prefix("source:") {
            let desc = self.host_snap.as_ref()
                .and_then(|s| s.sources.iter()
                    .find(|d| d.name == source).map(|d| d.desc.clone()));
            match desc {
                Some(desc) => {
                    let source = source.to_string();
                    self.host_async(action,
                        &format!("Input device {}", desc),
                        Some("sound"), None,
                        move || markhor_core::sound_set_source(&source));
                }
                None => {
                    self.status = format!(
                        "Input device {} no longer present",
                        markhor_core::names::sink_friendly_name(source));
                }
            }
        } else if let Some(port) = rest.strip_prefix("sink-port:") {
            let dev = self.host_snap.as_ref()
                .and_then(|s| s.sinks.iter()
                    .find(|d| d.is_default).cloned());
            match dev {
                Some(d) => {
                    let desc = d.ports.iter()
                        .find(|(id, _, _)| id == port)
                        .map(|(_, desc, _)| desc.clone())
                        .unwrap_or_else(|| port.to_string());
                    let (name, port) = (d.name.clone(), port.to_string());
                    self.host_async(action,
                        &format!("Output port {}", desc),
                        Some("sound"), None,
                        move || markhor_core::sound_set_port(true, &name, &port));
                }
                None => {
                    self.status = "No output device selected".into();
                }
            }
        } else if let Some(port) = rest.strip_prefix("source-port:") {
            let dev = self.host_snap.as_ref()
                .and_then(|s| s.sources.iter()
                    .find(|d| d.is_default).cloned());
            match dev {
                Some(d) => {
                    let desc = d.ports.iter()
                        .find(|(id, _, _)| id == port)
                        .map(|(_, desc, _)| desc.clone())
                        .unwrap_or_else(|| port.to_string());
                    let (name, port) = (d.name.clone(), port.to_string());
                    self.host_async(action,
                        &format!("Input port {}", desc),
                        Some("sound"), None,
                        move || markhor_core::sound_set_port(false, &name, &port));
                }
                None => {
                    self.status = "No input device selected".into();
                }
            }
        } else if let Some(id) = rest.strip_prefix("app-mute:") {
            let app = self.host_snap.as_ref()
                .and_then(|s| s.snd_apps.iter()
                    .find(|a| a.id == id).cloned());
            match app {
                Some(a) => {
                    let id = id.to_string();
                    self.host_async(action,
                        &format!("{} {}", if a.muted { "Unmute" }
                            else { "Mute" }, a.app),
                        Some("sound"), None,
                        move || markhor_core::sound_set_app_mute(&id, !a.muted));
                }
                None => {
                    self.status = "That app is no longer playing".into();
                }
            }
        } else if let Some(spec) = rest.strip_prefix("disp-mode:") {
            // spec = <output>:<mode>@<hz>
            if let Some((output, mode_hz)) = spec.split_once(':') {
                self.disp_apply_mode(action, output, mode_hz);
            }
        } else if let Some(spec) = rest.strip_prefix("disp-rotate:") {
            if let Some((output, rotation)) = spec.split_once(':') {
                self.disp_apply_rotation(action, output, rotation);
            }
        } else if let Some(spec) = rest.strip_prefix("disp-arrange:") {
            if let Some((output, how)) = spec.split_once(':') {
                self.disp_apply_arrange(action, output, how);
            }
        } else if let Some(output) = rest.strip_prefix("disp-primary:") {
            self.disp_apply_primary(action, output);
        } else if let Some(code) = rest.strip_prefix("kb-layout:") {
            let (layouts, _) = xkb_layouts();
            if !layouts.iter().any(|(c, _)| c == code) {
                self.status = format!(
                    "Keyboard layout {} is not available", code);
            } else {
                let code = code.to_string();
                let friendly = layout_friendly(&code);
                self.host_async(action,
                    &format!("Keyboard layout {}", friendly),
                    None, None, move || {
                        run_cmd("setxkbmap", &[&code])?;
                        cfg_write("keyboard.toml", "layout",
                            serde_json::json!(code));
                        cfg_write("keyboard.toml", "variant",
                            serde_json::json!(""));
                        Ok("applied; saved for re-apply at login".into())
                    });
            }
        } else if let Some(var) = rest.strip_prefix("kb-variant:") {
            let layout = markhor_core::read_toml_json(
                &markhor_core::config_file("keyboard.toml"))
                .get("layout").and_then(|v| v.as_str())
                .unwrap_or("us").to_string();
            let var = var.to_string();
            let friendly = format!("{} ({})",
                variant_friendly(&layout, &var), layout_friendly(&layout));
            self.host_async(action,
                &format!("Keyboard variant {}", friendly),
                None, None, move || {
                    if var.is_empty() {
                        run_cmd("setxkbmap", &[&layout])?;
                    } else {
                        run_cmd("setxkbmap", &[&layout, &var])?;
                    }
                    cfg_write("keyboard.toml", "variant",
                        serde_json::json!(var));
                    Ok("applied; saved for re-apply at login".into())
                });
        } else if let Some(zone) = rest.strip_prefix("timezone:") {
            if !list_zones().iter().any(|z| z == zone) {
                self.status = format!(
                    "Time zone {} not recognised",
                    markhor_core::names::timezone_friendly(zone));
            } else {
                let zone = zone.to_string();
                let friendly = markhor_core::names::timezone_friendly(&zone);
                self.host_async(action,
                    &format!("Time zone {}", friendly),
                    Some("date-time"), None,
                    move || timedatectl_run(&["set-timezone", &zone]));
            }
        } else if let Some(loc) = rest.strip_prefix("locale:") {
            let loc = loc.to_string();
            let friendly = markhor_core::names::locale_friendly(&loc);
            self.host_async(action,
                &format!("Language {}", friendly),
                None, None, move || {
                    let known = run_cmd("locale", &["-a"])
                        .map(|o| parse_locales(&o)).unwrap_or_default();
                    if !known.iter().any(|l| l == &loc) {
                        return Err(format!(
                            "language {} is not available", loc));
                    }
                    cfg_write("language.toml", "locale",
                        serde_json::json!(loc));
                    cfg_write("language.toml", "lang",
                        serde_json::json!(loc));
                    Ok("saved — takes effect at next login".into())
                });
        } else if let Some(printer) = rest.strip_prefix("printer-default:") {
            let printer = printer.to_string();
            let friendly = printer_friendly(&printer, "");
            self.host_async(action,
                &format!("Default printer {}", friendly),
                Some("printers"), None, move || {
                    let known = run_cmd("lpstat", &["-p"])
                        .map(|o| parse_lpstat(&o)).unwrap_or_default();
                    if !known.iter().any(|p| p == &printer) {
                        return Err(format!(
                            "printer {} is not configured", printer));
                    }
                    run_cmd("lpoptions", &["-d", &printer])
                });
        } else if let Some(profile) = rest.strip_prefix("power-profile:") {
            let profile = profile.to_string();
            let friendly =
                markhor_core::names::power_profile_friendly(&profile);
            self.host_async(action,
                &format!("Power profile {}", friendly),
                Some("battery"), None, move || {
                    let (known, _) = run_cmd("powerprofilesctl", &["list"])
                        .map(|o| parse_power_profiles(&o))
                        .unwrap_or_default();
                    if !known.iter().any(|p| p == &profile) {
                        return Err(format!(
                            "power profile {} is not offered", profile));
                    }
                    run_cmd("powerprofilesctl", &["set", &profile])
                });
        } else if let Some(profile) = rest.strip_prefix("accel:") {
            if profile != "adaptive" && profile != "flat" {
                self.status = format!(
                    "Acceleration profile {} is not offered",
                    markhor_core::names::prettify_name(profile));
            } else {
                let profile = profile.to_string();
                let friendly = if profile == "flat" { "Flat" }
                    else { "Adaptive" };
                self.host_async(action,
                    &format!("Acceleration profile {}", friendly),
                    Some("mouse"), None, move || {
                        let pointers = run_cmd("xinput", &["list"])
                            .map(|o| parse_xinput_pointers(&o))
                            .unwrap_or_default();
                        if pointers.is_empty() {
                            return Err(
                                "no pointer devices reported".into());
                        }
                        let (a, b) = if profile == "flat" {
                            ("0", "1")
                        } else { ("1", "0") };
                        let mut applied = 0usize;
                        let mut last: Result<String, String> =
                            Err("no device accepted the property".into());
                        for (id, _) in &pointers {
                            let r = run_cmd("xinput", &["set-prop", id,
                                "libinput Accel Profile Enabled", a, b]);
                            if r.is_ok() { applied += 1; }
                            last = r;
                        }
                        if applied > 0 {
                            cfg_write("mouse.toml", "accel_profile",
                                serde_json::json!(profile));
                            last = Ok(String::new());
                        }
                        last
                    });
            }
        } else if let Some(dev) = rest.strip_prefix("disk-detail:") {
            if self.storage_sel == dev {
                self.storage_sel.clear();
            } else {
                self.storage_sel = dev.to_string();
                if let Some(d) = self.host_snap.as_ref()
                    .and_then(|s| s.disks.iter()
                        .find(|d| format!("/dev/{}", d.name) == dev))
                {
                    self.disk_label = d.label.trim().to_string();
                    self.disk_label_c = self.disk_label.len();
                }
            }
            self.status = if self.storage_sel.is_empty() {
                "Details closed".into()
            } else {
                format!("Details: {}", self.disk_name_for(dev))
            };
        } else if let Some(dev) = rest.strip_prefix("mount:") {
            let name = self.disk_name_for(dev);
            let dev = dev.to_string();
            self.host_async(action, &format!("Mount {}", name),
                Some("storage"), None,
                move || {
                    disk_guard(&dev, &|_, d| {
                        if matches!(d.fstype.as_str(), "swap"
                            | "crypto_LUKS" | "LVM2_member"
                            | "linux_raid_member" | "")
                        { Some("not a mountable filesystem".into()) }
                        else if !d.mounts.is_empty() {
                            Some("already mounted".into())
                        } else { None }
                    })?;
                    run_cmd("udisksctl", &["mount", "-b", &dev])
                });
        } else if let Some(dev) = rest.strip_prefix("unmount:") {
            let name = self.disk_name_for(dev);
            let dev = dev.to_string();
            self.host_async(action, &format!("Unmount {}", name),
                Some("storage"), None,
                move || {
                    disk_guard(&dev, &|_, d| unmount_refusal(d))?;
                    run_cmd("udisksctl", &["unmount", "-b", &dev])
                });
        } else if let Some(dev) = rest.strip_prefix("eject:") {
            let name = self.disk_name_for(dev);
            self.confirm_action = Some(format!("eject:{}", dev));
            self.confirm_label = format!(
                "eject / power off {} (unmounts it first)", name);
            self.status = format!("Confirm ejecting {}", name);
        } else if let Some(dev) = rest.strip_prefix("disk-check:") {
            let row = self.host_snap.as_ref()
                .and_then(|s| s.disks.iter()
                    .find(|d| format!("/dev/{}", d.name) == dev)
                    .cloned());
            match row {
                Some(d) if !d.mount.is_empty() => {
                    self.status = format!(
                        "{} is mounted — unmount it before checking \
                         its filesystem", disk_friendly_label(&d));
                }
                Some(d) => {
                    if fsck_argv(&d.fstype, dev, &|c| cmd_exists(c))
                        .is_none()
                    {
                        self.status = format!(
                            "Checking a {} filesystem is not available \
                             on this machine (check tool missing)",
                            markhor_core::names::fstype_friendly(&d.fstype));
                    } else {
                        let name = disk_friendly_label(&d);
                        self.confirm_action = Some(format!(
                            "disk-check:{}:{}", dev, d.fstype));
                        self.confirm_label = format!(
                            "check {} read-only (nothing is repaired; \
                             administrator authentication)", name);
                        self.status = format!(
                            "Confirm checking {}", name);
                    }
                }
                None => {
                    self.status = "That volume is no longer present".into();
                }
            }
        } else if let Some(dev) = rest.strip_prefix("disk-grow:") {
            let row = self.host_snap.as_ref()
                .and_then(|s| s.disks.iter()
                    .find(|d| format!("/dev/{}", d.name) == dev)
                    .cloned());
            match row {
                Some(d) => {
                    if grow_argv(&d.fstype, dev, &d.mount).is_none() {
                        self.status = format!(
                            "Growing a {} filesystem from Settings is \
                             not supported{} — use a dedicated tool",
                            markhor_core::names::fstype_friendly(&d.fstype),
                            if d.mount.is_empty()
                                && matches!(d.fstype.as_str(), "btrfs" | "xfs")
                            { " while unmounted" } else { "" });
                    } else {
                        let name = disk_friendly_label(&d);
                        self.confirm_action = Some(format!(
                            "disk-grow:{}:{}:{}", dev, d.fstype, d.mount));
                        self.confirm_label = format!(
                            "grow {} to fill its partition \
                             (administrator authentication)", name);
                        self.status = format!(
                            "Confirm growing {}", name);
                    }
                }
                None => {
                    self.status = "That volume is no longer present".into();
                }
            }
        } else if let Some(dev) = rest.strip_prefix("luks-lock:") {
            let name = self.disk_name_for(dev);
            self.confirm_action = Some(format!("luks-lock:{}", dev));
            self.confirm_label = format!(
                "lock {} (the decrypted volume must be unmounted)",
                name);
            self.status = format!("Confirm locking {}", name);
        } else if let Some(spec) = rest.strip_prefix("format:") {
            if let Some((dev, fs)) = spec.rsplit_once(':') {
                let name = self.disk_name_for(dev);
                self.confirm_action =
                    Some(format!("format:{}:{}", dev, fs));
                self.confirm_label = format!(
                    "erase {} and format it as {} (all data lost)",
                    name, markhor_core::names::fstype_friendly(fs));
                self.status = format!(
                    "Confirm formatting {} as {} — this erases it",
                    name, markhor_core::names::fstype_friendly(fs));
            }
        } else if let Some(name) = rest.strip_prefix("user-passwd:") {
            let cur = std::env::var("USER").unwrap_or_default();
            if name == cur {
                let r = spawn_terminal(&["passwd".into()]);
                self.host_result(
                    "Change your password (current password \
                     asked in the terminal)", r);
            } else {
                let r = spawn_terminal(&["pkexec".into(),
                    "passwd".into(), name.to_string()]);
                self.host_result(&format!(
                    "Password for {} (administrator prompt in \
                     terminal)", name), r);
            }
        } else if let Some(name) = rest.strip_prefix("user-remove:") {
            let cur = std::env::var("USER").unwrap_or_default();
            if name == cur || name == "root" {
                self.status = format!("Refusing to remove {} here", name);
            } else {
                self.confirm_action =
                    Some(format!("user-remove:{}", name));
                self.confirm_label = format!(
                    "remove user {} (home directory is kept)", name);
                self.status = format!("Confirm removing user {}", name);
            }
        } else if let Some(uuid) = rest.strip_prefix("conn-forget:") {
            let name = self.host_snap.as_ref()
                .and_then(|s| s.conns.iter()
                    .find(|c| c.uuid == uuid)
                    .map(|c| c.name.clone()))
                .unwrap_or_else(|| uuid.to_string());
            self.confirm_action = Some(format!("conn-forget:{}", uuid));
            self.confirm_label = format!(
                "forget saved connection “{}” (its password is \
                 removed from NetworkManager)", name);
            self.status = format!("Confirm forgetting “{}”", name);
        } else if let Some(uuid) = rest.strip_prefix("vpn-up:") {
            let uuid = uuid.to_string();
            self.host_async(action, "Connect VPN", Some("network"),
                None, move || {
                    run_cmd("nmcli", &["connection", "up", &uuid])
                        .map(|_| "VPN connected".into())
                });
        } else if let Some(uuid) = rest.strip_prefix("vpn-down:") {
            let uuid = uuid.to_string();
            self.host_async(action, "Disconnect VPN", Some("network"),
                None, move || {
                    run_cmd("nmcli", &["connection", "down", &uuid])
                        .map(|_| "VPN disconnected".into())
                });
        } else if let Some(mode) = rest.strip_prefix("proxy-mode:") {
            if !matches!(mode, "none" | "manual" | "auto") {
                self.status = "Proxy mode not recognised".into();
            } else {
                let mode = mode.to_string();
                self.host_async(action, "Proxy mode", Some("network"),
                    None, move || {
                        run_cmd("gsettings", &["set",
                            "org.gnome.system.proxy", "mode", &mode])
                            .map(|_| format!("proxy mode: {}", mode))
                    });
            }
        } else if let Some(name) = rest.strip_prefix("user-sel:") {
            self.user_sel = name.to_string();
            if let Some(u) = self.host_snap.as_ref()
                .and_then(|s| s.users.iter()
                    .find(|u| u.name == name).cloned())
            {
                self.full_name = u.gecos.trim().to_string();
                self.full_name_c = self.full_name.len();
            }
            self.status = format!("Selected user {}", name);
        } else if let Some(spec) = rest.strip_prefix("user-type:") {
            if let Some((user, kind)) = spec.rsplit_once(':') {
                let snap = self.host_snap.clone();
                let admins = snap.as_ref()
                    .map(|s| s.admins.clone()).unwrap_or_default();
                let group = snap.as_ref()
                    .map(|s| s.admin_group.clone())
                    .unwrap_or_else(|| "sudo".into());
                let is_admin = admins.iter().any(|a| a == user);
                if kind == "standard" && is_admin
                    && admins.len() <= 1
                {
                    self.status = format!(
                        "{} is the only administrator — make another \
                         user an administrator first", user);
                } else if kind == "admin" && !is_admin {
                    let (user, group) =
                        (user.to_string(), group.clone());
                    let what = format!("Make {} an administrator", user);
                    self.host_async(action, &what, Some("users"), None,
                        move || pkexec_run(&["usermod", "-aG", &group,
                            &user]).map(|_| format!(
                            "{} is now an administrator ({})",
                            user, group)));
                } else if kind == "standard" && is_admin {
                    let (user, group) =
                        (user.to_string(), group.clone());
                    let what = format!("Make {} a standard user", user);
                    self.host_async(action, &what, Some("users"), None,
                        move || pkexec_run(&["gpasswd", "-d", &user,
                            &group]).map(|_| format!(
                            "{} is now a standard user", user)));
                } else {
                    self.status = format!(
                        "{} already has that account type", user);
                }
            }
        } else if let Some(dir) = rest.strip_prefix("dt-month:") {
            if let Some((y, mo, d, h, mi)) = self.dt_sel {
                let total = y * 12 + mo as i32 - 1
                    + if dir == "+" { 1 } else { -1 };
                let (ny, nmo) = (total.div_euclid(12),
                    (total.rem_euclid(12) + 1) as u32);
                let nd = d.min(days_in_month(ny, nmo));
                self.dt_sel = Some((ny, nmo, nd, h, mi));
                self.status = format!("{} {}", month_name(nmo), ny);
            }
        } else if let Some(day) = rest.strip_prefix("dt-day:") {
            if let (Some((y, mo, _, h, mi)), Ok(d)) =
                (self.dt_sel, day.parse::<u32>())
            {
                if d >= 1 && d <= days_in_month(y, mo) {
                    self.dt_sel = Some((y, mo, d, h, mi));
                    self.status = format!("{} {} {} selected",
                        d, month_name(mo), y);
                }
            }
        } else if let Some(dir) = rest.strip_prefix("dt-hour:") {
            if let Some((y, mo, d, h, mi)) = self.dt_sel {
                let nh = (h as i32 + if dir == "+" { 1 } else { -1 })
                    .rem_euclid(24) as u32;
                self.dt_sel = Some((y, mo, d, nh, mi));
            }
        } else if let Some(dir) = rest.strip_prefix("dt-min:") {
            if let Some((y, mo, d, h, mi)) = self.dt_sel {
                let nm = (mi as i32 + if dir == "+" { 5 } else { -5 })
                    .rem_euclid(60) as u32;
                self.dt_sel = Some((y, mo, d, h, nm));
            }
        } else if let Some(q) = rest.strip_prefix("printer-test:") {
            let q = q.to_string();
            let what = format!("Test page on {}", q);
            self.host_async(action, &what, Some("printers"), None,
                move || {
                    run_cmd_stdin("lp", &["-d", &q, "-t",
                        "Markhor test page"],
                        "Markhor test page\n\nIf you can read this, \
                         the printer works.\n")
                        .map(|o| if o.is_empty() {
                            "test page queued".into()
                        } else { o })
                });
        } else if let Some(q) = rest.strip_prefix("printer-remove:") {
            self.confirm_action =
                Some(format!("printer-remove:{}", q));
            self.confirm_label = format!(
                "remove printer {} (its queue and jobs are deleted)",
                q);
            self.status = format!("Confirm removing printer {}", q);
        } else if let Some(id) = rest.strip_prefix("job-cancel:") {
            let id = id.to_string();
            let what = format!("Cancel job {}", id);
            self.host_async(action, &what, Some("printers"), None,
                move || run_cmd("cancel", &[&id])
                    .map(|_| format!("job {} cancelled", id)));
        } else if let Some(dir) =
            rest.strip_prefix("low-power-threshold:")
        {
            let cur = markhor_core::read_toml_json(
                &markhor_core::config_file("battery.toml"))
                .get("low_power_threshold").and_then(|v| v.as_i64())
                .unwrap_or(20);
            let next = (cur + if dir == "+" { 5 } else { -5 })
                .clamp(5, 90);
            self.cfg_set("battery.toml", "low_power_threshold",
                serde_json::json!(next));
            self.status = format!(
                "Low Power Mode switches at or below {}%", next);
        } else if let Some(choice) = rest.strip_prefix("caps-remap:") {
            if !matches!(choice, "none" | "control" | "escape"
                         | "super")
            {
                self.status = "Caps Lock choice not recognised".into();
            } else {
                let choice = choice.to_string();
                let friendly = markhor_core::caps_remap_friendly(&choice);
                self.host_async(action,
                    &format!("Caps Lock as {}", friendly),
                    Some("keyboard"), None, move || {
                        let pke = run_cmd("xmodmap", &["-pke"])
                            .unwrap_or_default();
                        let code = markhor_core::caps_keycode(&pke)
                            .unwrap_or(66);
                        let exprs = markhor_core::caps_remap_exprs(
                            &choice, code)
                            .ok_or_else(|| "invalid choice"
                                .to_string())?;
                        for e in &exprs {
                            run_cmd("xmodmap", &["-e", e])?;
                        }
                        cfg_write("keyboard.toml", "caps_remap",
                            serde_json::json!(choice));
                        Ok(format!("Caps Lock is now {} \
                            (re-applied at login)", friendly))
                    });
            }
        } else if let Some(spec) = rest.strip_prefix("motion-dur:") {
            if let Some((token, dir)) = spec.rsplit_once(':') {
                let m = self.theme.metrics.clone();
                let base = match token {
                    "minimise_animation_ms" => Some(m.minimise_animation_ms),
                    "launchpad_animation_ms" => Some(m.launchpad_animation_ms),
                    "popover_animation_ms" => Some(m.popover_animation_ms),
                    "menu_animation_ms" => Some(m.menu_animation_ms),
                    "banner_animation_ms" => Some(m.banner_animation_ms),
                    "mission_control_animation_ms" =>
                        Some(m.mission_control_animation_ms),
                    "spotlight_animation_ms" => Some(m.spotlight_animation_ms),
                    "control_center_animation_ms" =>
                        Some(m.control_center_animation_ms),
                    "window_animation_ms" => Some(m.window_animation_ms),
                    "workspace_animation_ms" => Some(m.workspace_animation_ms),
                    "page_animation_ms" => Some(m.page_animation_ms),
                    _ => None,
                };
                match base {
                    Some(cur) => {
                        let next = (cur as i64
                            + if dir == "+" { 20 } else { -20 })
                            .clamp(0, 1000);
                        self.metrics_override_set(token,
                            serde_json::json!(next));
                        self.motion_start = std::time::Instant::now();
                        let label = match token {
                            "minimise_animation_ms" => "Minimise animation",
                            "launchpad_animation_ms" => "Markpad animation",
                            "popover_animation_ms" => "Popover animation",
                            "menu_animation_ms" => "Menu animation",
                            "banner_animation_ms" => "Banner animation",
                            "mission_control_animation_ms" =>
                                "Mission Deck animation",
                            "spotlight_animation_ms" => "Moonlight animation",
                            "control_center_animation_ms" =>
                                "Control Hub animation",
                            "window_animation_ms" => "Window animation",
                            "workspace_animation_ms" => "Places animation",
                            "page_animation_ms" => "Page animation",
                            _ => "Animation",
                        };
                        self.status =
                            format!("{} {} ms (live)", label, next);
                    }
                    None => self.status =
                        "Unknown animation setting".into(),
                }
            }
        } else {
            self.status = "That action is not available".into();
        }
    }

    /// v0.0.231 display changes: apply via xrandr on
    /// a worker, arm the 15 s Keep/Revert confirm
    /// with the exact revert argv, save display.toml
    /// tokens only on Keep.
    fn disp_output(&self, output: &str) -> Option<OutputInfo> {
        self.host_snap.as_ref()
            .and_then(|s| s.outputs.iter()
                .find(|o| o.name == output).cloned())
    }

    fn disp_apply_mode(&mut self, action: &str, output: &str,
                       mode_hz: &str) {
        let Some(o) = self.disp_output(output) else {
            self.status = format!(
                "Display {} is no longer present",
                display_friendly(output));
            return;
        };
        let (mode, hz) = match mode_hz.split_once('@') {
            Some((m, h)) => (m.to_string(), h.parse::<f64>().ok()),
            None => (mode_hz.to_string(), None),
        };
        if !o.modes.iter().any(|(m, _)| m == &mode) {
            self.status = format!(
                "Resolution {} is not offered by {}",
                markhor_core::names::resolution_friendly(&mode, hz),
                display_friendly(output));
            return;
        }
        if mode == o.current
            && hz.map(|h| o.current_hz
                .map(|c| (c - h).abs() < 1.0).unwrap_or(false))
                .unwrap_or(true)
        {
            self.status = format!("Resolution already {}",
                markhor_core::names::resolution_friendly(&mode, hz));
            return;
        }
        let scale = markhor_core::read_toml_json(
            &markhor_core::config_file("display.toml"))
            .get("scale").and_then(|v| v.as_f64()).unwrap_or(1.0);
        let mut args: Vec<String> = vec![
            "--output".into(), output.into(),
            "--mode".into(), mode.clone(),
        ];
        if let Some(h) = hz {
            args.push("--rate".into());
            args.push(format!("{:.0}", h));
        }
        if (scale - 1.0).abs() >= 0.001 {
            args.push("--scale".into());
            args.push(format!("{}x{}", scale, scale));
        }
        let mut revert: Vec<String> = vec![
            "--output".into(), output.into(),
            "--mode".into(), o.current.clone(),
        ];
        if let Some(h) = o.current_hz {
            revert.push("--rate".into());
            revert.push(format!("{:.0}", h));
        }
        let label = format!("{} on {}",
            markhor_core::names::resolution_friendly(&mode, hz),
            display_friendly(output));
        let disp = DispConfirm {
            label: label.clone(),
            revert_label: markhor_core::names::resolution_friendly(
                &o.current, o.current_hz),
            revert_args: revert,
            save: vec![
                ("mode".into(), serde_json::json!(mode)),
                ("output".into(), serde_json::json!(output)),
                ("rate".into(), serde_json::json!(
                    hz.map(|h| format!("{:.0}", h)).unwrap_or_default())),
            ],
            deadline: std::time::Instant::now()
                + std::time::Duration::from_secs(15),
        };
        self.host_async(action, &format!("Resolution {}", label),
            Some("displays"), Some(disp), move || {
                run_cmd("xrandr",
                    &args.iter().map(|s| s.as_str()).collect::<Vec<_>>())
                    .map(|_| "applied — confirm within 15s or it reverts".into())
            });
    }

    fn disp_apply_rotation(&mut self, action: &str, output: &str,
                           rotation: &str) {
        let Some(o) = self.disp_output(output) else {
            self.status = format!(
                "Display {} is no longer present",
                display_friendly(output));
            return;
        };
        if !matches!(rotation, "normal" | "left" | "right" | "inverted") {
            self.status = "That rotation is not offered".into();
            return;
        }
        if rotation == o.rotation {
            self.status = "Rotation already set".into();
            return;
        }
        let args: Vec<String> = vec![
            "--output".into(), output.into(),
            "--rotate".into(), rotation.into(),
        ];
        let friendly = match rotation {
            "left" => "rotated left",
            "right" => "rotated right",
            "inverted" => "upside down",
            _ => "normal orientation",
        };
        let label = format!("{} ({})", display_friendly(output), friendly);
        let disp = DispConfirm {
            label: label.clone(),
            revert_label: format!("{} ({})",
                display_friendly(output), o.rotation),
            revert_args: vec![
                "--output".into(), output.into(),
                "--rotate".into(), o.rotation.clone(),
            ],
            save: vec![
                ("rotation".into(), serde_json::json!(rotation)),
                ("output".into(), serde_json::json!(output)),
            ],
            deadline: std::time::Instant::now()
                + std::time::Duration::from_secs(15),
        };
        self.host_async(action, &format!("Rotation {}", label),
            Some("displays"), Some(disp), move || {
                run_cmd("xrandr",
                    &args.iter().map(|s| s.as_str()).collect::<Vec<_>>())
                    .map(|_| "applied — confirm within 15s or it reverts".into())
            });
    }

    fn disp_apply_arrange(&mut self, action: &str, output: &str,
                          how: &str) {
        let Some(snap) = self.host_snap.clone() else {
            self.status = "Reading displays…".into();
            return;
        };
        let Some(other) = snap.outputs.iter()
            .find(|o| o.connected && o.name != output).cloned()
        else {
            self.status = "Arranging needs a second connected display".into();
            return;
        };
        let Some(o) = snap.outputs.iter()
            .find(|o| o.name == output).cloned()
        else {
            self.status = format!(
                "Display {} is no longer present",
                display_friendly(output));
            return;
        };
        let flag = match how {
            "mirror" => "--same-as",
            "right-of" => "--right-of",
            "left-of" => "--left-of",
            "above" => "--above",
            "below" => "--below",
            _ => {
                self.status = "That arrangement is not offered".into();
                return;
            }
        };
        let args: Vec<String> = vec![
            "--output".into(), output.into(),
            flag.into(), other.name.clone(),
        ];
        if how == "mirror" && !other.current.is_empty() {
            // Mirror at the other display's mode when
            // this output offers it.
            if o.modes.iter().any(|(m, _)| m == &other.current) {
                let mut a = args.clone();
                a.push("--mode".into());
                a.push(other.current.clone());
                return self.disp_arrange_job(
                    action, output, how, &other, &o, a);
            }
        }
        self.disp_arrange_job(action, output, how, &other, &o, args);
    }

    fn disp_arrange_job(&mut self, action: &str, output: &str,
                        how: &str, other: &OutputInfo,
                        o: &OutputInfo, args: Vec<String>) {
        let label = format!("{} {} {}",
            display_friendly(output),
            match how {
                "mirror" => "mirroring",
                "right-of" => "right of",
                "left-of" => "left of",
                "above" => "above",
                _ => "below",
            },
            display_friendly(&other.name));
        let disp = DispConfirm {
            label: label.clone(),
            revert_label: format!("{} at {},{}",
                display_friendly(output), o.pos.0, o.pos.1),
            revert_args: vec![
                "--output".into(), output.into(),
                "--pos".into(), format!("{}x{}", o.pos.0, o.pos.1),
                "--mode".into(), o.current.clone(),
            ],
            save: vec![
                ("arrangement".into(),
                 serde_json::json!(format!("{}:{}", how, other.name))),
                ("output".into(), serde_json::json!(output)),
            ],
            deadline: std::time::Instant::now()
                + std::time::Duration::from_secs(15),
        };
        self.host_async(action, &format!("Arrange {}", label),
            Some("displays"), Some(disp), move || {
                run_cmd("xrandr",
                    &args.iter().map(|s| s.as_str()).collect::<Vec<_>>())
                    .map(|_| "applied — confirm within 15s or it reverts".into())
            });
    }

    fn disp_apply_primary(&mut self, action: &str, output: &str) {
        let Some(snap) = self.host_snap.clone() else {
            self.status = "Reading displays…".into();
            return;
        };
        let prev = snap.outputs.iter()
            .find(|o| o.connected && o.primary)
            .map(|o| o.name.clone()).unwrap_or_default();
        if prev == output {
            self.status = format!(
                "{} is already the main display",
                display_friendly(output));
            return;
        }
        let args: Vec<String> = vec![
            "--output".into(), output.into(), "--primary".into(),
        ];
        let label = format!("{} as main display",
            display_friendly(output));
        let disp = DispConfirm {
            label: label.clone(),
            revert_label: format!("{} as main display",
                display_friendly(&prev)),
            revert_args: vec![
                "--output".into(), prev.clone(), "--primary".into(),
            ],
            save: vec![
                ("primary".into(), serde_json::json!(output)),
                ("output".into(), serde_json::json!(output)),
            ],
            deadline: std::time::Instant::now()
                + std::time::Duration::from_secs(15),
        };
        self.host_async(action, &label,
            Some("displays"), Some(disp), move || {
                run_cmd("xrandr",
                    &args.iter().map(|s| s.as_str()).collect::<Vec<_>>())
                    .map(|_| "applied — confirm within 15s or it reverts".into())
            });
    }

    fn host_execute_confirmed(&mut self, pending: &str) {
        // v0.0.231: confirmed destructive/admin work
        // also runs async (polkit prompt never freezes
        // Settings). Confirm was already given.
        let action = format!("host:confirm:{}", pending);
        if pending == "trash-empty" {
            self.host_async(&action, "Empty Trash",
                Some("storage"), None, move || {
                    if cmd_exists("gio") {
                        run_cmd("gio", &["trash", "--empty"])
                            .map(|_| "Trash emptied".into())
                    } else {
                        empty_trash_native()
                    }
                });
        } else if pending == "trim-run" {
            self.host_async(&action, "Run TRIM",
                Some("storage"), None, move || {
                    pkexec_run(&["fstrim", "-av"])
                });
        } else if let Some(mac) = pending.strip_prefix("bt-forget:") {
            let name = self.bt_name_for(mac);
            let mac = mac.to_string();
            self.host_async(&action, &format!("Forget {}", name),
                Some("bluetooth"), None,
                move || markhor_core::bt_forget(&mac));
        } else if let Some(dev) = pending.strip_prefix("eject:") {
            let name = self.disk_name_for(dev);
            let dev = dev.to_string();
            self.host_async(&action, &format!("Eject {}", name),
                Some("storage"), None,
                move || {
                    disk_guard(&dev, &|_, d| poweroff_refusal(d))?;
                    run_cmd("udisksctl", &["power-off", "-b", &dev])
                });
        } else if let Some(dev) = pending.strip_prefix("luks-lock:") {
            let name = self.disk_name_for(dev);
            let dev = dev.to_string();
            self.host_async(&action, &format!("Lock {}", name),
                Some("storage"), None,
                move || {
                    disk_guard(&dev, &|disks, d|
                        luks_lock_refusal(disks, d))?;
                    run_cmd("udisksctl", &["lock", "-b", &dev])
                });
        } else if let Some(spec) = pending.strip_prefix("disk-label:") {
            // spec = <dev>:<fs>:<label> (label may hold ':')
            let mut it = spec.splitn(3, ':');
            if let (Some(dev), Some(fs), Some(label)) =
                (it.next(), it.next(), it.next())
            {
                let (dev, fs, label) = (dev.to_string(), fs.to_string(),
                    label.to_string());
                let name = self.disk_name_for(&dev);
                self.host_async(&action,
                    &format!("Rename {} to “{}”", name, label),
                    Some("storage"), None, move || {
                        let argv = label_tool_argv(&fs, &dev, &label,
                            &|c| cmd_exists(c))
                            .ok_or_else(|| format!(
                                "label tool for {} is not installed", fs))?;
                        pkexec_run(&argv.iter().map(|s| s.as_str())
                            .collect::<Vec<_>>())
                    });
            }
        } else if let Some(spec) = pending.strip_prefix("disk-check:") {
            if let Some((dev, fs)) = spec.rsplit_once(':') {
                let (dev, fs) = (dev.to_string(), fs.to_string());
                let name = self.disk_name_for(&dev);
                self.host_async(&action,
                    &format!("Check {}", name),
                    Some("storage"), None, move || {
                        let argv = fsck_argv(&fs, &dev,
                            &|c| cmd_exists(c))
                            .ok_or_else(|| format!(
                                "check tool for {} is not installed", fs))?;
                        // e2fsck -n exits 0 clean, 1+ issues:
                        // surface its report either way.
                        match pkexec_run(&argv.iter()
                            .map(|s| s.as_str()).collect::<Vec<_>>())
                        {
                            Ok(out) => Ok(if out.is_empty() {
                                "filesystem check clean (read-only)".into()
                            } else { out }),
                            Err(e) => Err(e),
                        }
                    });
            }
        } else if let Some(spec) = pending.strip_prefix("disk-grow:") {
            // spec = <dev>:<fs>:<mount>
            let mut it = spec.splitn(3, ':');
            if let (Some(dev), Some(fs), Some(mount)) =
                (it.next(), it.next(), it.next())
            {
                let (dev, fs, mount) = (dev.to_string(), fs.to_string(),
                    mount.to_string());
                let name = self.disk_name_for(&dev);
                self.host_async(&action,
                    &format!("Grow {}", name),
                    Some("storage"), None, move || {
                        let argv = grow_argv(&fs, &dev, &mount)
                            .ok_or_else(|| format!(
                                "growing {} is not supported here", fs))?;
                        pkexec_run(&argv.iter().map(|s| s.as_str())
                            .collect::<Vec<_>>())
                    });
            }
        } else if let Some(name) = pending.strip_prefix("user-remove:") {
            let r = spawn_terminal(&["pkexec".into(), "userdel".into(),
                name.to_string()]);
            self.host_result(&format!(
                "Remove user {} (administrator prompt in terminal; \
                 home kept)", name), r);
        } else if let Some(spec) = pending.strip_prefix("format:") {
            if let Some((dev, fs)) = spec.rsplit_once(':') {
                // Snapshot-side refusal for a clear status;
                // the worker re-reads the tree and guards
                // again immediately before mkfs (S14-269).
                let refusal = self.host_snap.as_ref().and_then(|s| {
                    s.disks.iter()
                        .find(|d| format!("/dev/{}", d.name) == dev)
                        .and_then(|d| format_refusal(&s.disks, d))
                });
                let mkfs = match fs {
                    "ext4" => Some("mkfs.ext4"),
                    "xfs" => Some("mkfs.xfs"),
                    "btrfs" => Some("mkfs.btrfs"),
                    "vfat" => Some("mkfs.vfat"),
                    _ => None,
                };
                if let Some(why) = refusal {
                    self.status = format!(
                        "Refused: {} is {} — nothing was done",
                        self.disk_name_for(dev), why);
                } else if mkfs.map(|c| !cmd_exists(c)).unwrap_or(true) {
                    self.status = format!(
                        "Formatting as {} is not available on this machine",
                        markhor_core::names::fstype_friendly(fs));
                } else {
                    let tool = mkfs.unwrap().to_string();
                    let (dev, fs) = (dev.to_string(), fs.to_string());
                    let name = self.disk_name_for(&dev);
                    self.host_async(&action,
                        &format!("Format {} as {}", name,
                            markhor_core::names::fstype_friendly(&fs)),
                        Some("storage"), None, move || {
                            disk_guard(&dev, &|disks, d|
                                format_refusal(disks, d))?;
                            let args: Vec<&str> = if fs == "ext4" {
                                vec![&tool, "-F", &dev]
                            } else if fs == "vfat" {
                                vec![&tool, "-I", &dev]
                            } else {
                                vec![&tool, "-f", &dev]
                            };
                            pkexec_run(&args)
                        });
                }
            }
        } else if let Some(uuid) = pending.strip_prefix("conn-forget:") {
            let uuid = uuid.to_string();
            self.host_async(&action, "Forget connection",
                Some("network"), None, move || {
                    run_cmd("nmcli", &["connection", "delete", &uuid])
                        .map(|_| "connection forgotten".into())
                });
        } else if let Some(q) = pending.strip_prefix("printer-remove:") {
            let q = q.to_string();
            let what = format!("Remove printer {}", q);
            self.host_async(&action, &what, Some("printers"), None,
                move || pkexec_run(&["lpadmin", "-x", &q])
                    .map(|_| format!("printer {} removed", q)));
        } else if pending == "notif-history-clear" {
            self.host_async(&action, "Clear notification history",
                None, None, move || {
                    // S14-161: the daemon owns history in
                    // memory; deleting the file alone was
                    // resurrected on the next notification.
                    match markhor_ipc::call("notify",
                        &serde_json::json!({"cmd": "clear-history"}))
                    {
                        Ok(v) if v.get("ok").and_then(|o| o.as_bool())
                            == Some(true) =>
                            Ok("notification history cleared".into()),
                        _ => {
                            // No daemon running: the file is
                            // the only copy.
                            let path = markhor_core::data_dir()
                                .join("notifications.json");
                            match std::fs::remove_file(&path) {
                                Ok(()) => Ok(
                                    "notification history cleared".into()),
                                Err(e) if e.kind()
                                    == std::io::ErrorKind::NotFound =>
                                    Ok("history was already empty".into()),
                                Err(e) => Err(format!(
                                    "could not clear history: {}", e)),
                            }
                        }
                    }
                });
        } else if let Some(spec) = pending.strip_prefix("keybind-swap:") {
            let parts: Vec<&str> = spec.splitn(3, ':').collect();
            if parts.len() == 3 {
                let (action2, other, text) = (parts[0], parts[1], parts[2]);
                let mut all = markhor_core::keybinds::load();
                let old = all.get(action2).cloned().unwrap_or_default();
                all.insert(other.to_string(), old);
                all.insert(action2.to_string(), text.to_string());
                let mut out = String::from(
                    "# Markhor global shortcuts — edited by Settings -> Keyboard -> Shortcuts.\n");
                for (k, v) in &all {
                    out.push_str(&format!("{} = \"{}\"\n", k, v));
                }
                self.status = match std::fs::write(
                    markhor_core::config_file("keybindings.toml"), out)
                {
                    Ok(()) => format!(
                        "Shortcuts swapped — {} is now {} (live)",
                        action2, text),
                    Err(e) => format!("Could not save shortcuts: {}", e),
                };
                println!("KEYBIND_SWAP action={} other={} binding={}",
                    action2, other, text);
            }
        } else {
            self.status = "Nothing to confirm".into();
        }
    }

    /// Host slider press/drag (volume / brightness),
    /// same hit geometry as the Theme Editor sliders.
    fn host_slider_press(&mut self, x: i32, y: i32) -> bool {
        let Some(hit) = self.hits.iter()
            .find(|h| x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h)
            .cloned()
        else { return false };
        if !hit.action.starts_with("hslider:") { return false; }
        self.host_drag = Some((hit.action.clone(), hit.x, hit.w));
        self.host_slider_apply(&hit.action, hit.x, hit.w, x);
        true
    }

    /// v0.1.4: one animation/Dock slider tick. Returns false
    /// for sliders that are not ours. Ranges mirror the
    /// te_slider calls on Motion / Desktop & Dock.
    fn motion_slider_apply(&mut self, action: &str, frac: f64) -> bool {
        let lerp = |lo: f64, hi: f64| lo + frac * (hi - lo);
        let round2 = |v: f64| (v * 100.0).round() / 100.0;
        let (key, value, status): (&str, serde_json::Value, String) = match action {
            "hslider:anim-speed" => {
                let speed = round2(lerp(0.25, 3.0));
                ("animation_scale", serde_json::json!(round2(1.0 / speed)),
                 format!("Animation speed {:.2}\u{d7} (live)", speed))
            }
            "hslider:anim-intensity" => {
                let v = round2(lerp(0.0, 1.5));
                ("animation_intensity", serde_json::json!(v),
                 format!("Animation intensity {:.0}% (live)", v * 100.0))
            }
            "hslider:dock-opacity" => {
                let v = round2(lerp(0.35, 1.0));
                ("dock_alpha", serde_json::json!(v),
                 format!("Dock opacity {:.0}% (live; without a compositor the card blends toward the wallpaper colour)", v * 100.0))
            }
            "hslider:dock-mag" => {
                let v = round2(lerp(0.10, 1.0));
                ("dock_magnification", serde_json::json!(v),
                 format!("Magnification size +{:.0}% (live)", v * 100.0))
            }
            "hslider:dock-speed" => {
                let speed = lerp(0.25, 3.0);
                ("dock_animation_ms", serde_json::json!((120.0 / speed).round() as u64),
                 format!("Dock motion speed {:.2}\u{d7} (live)", speed))
            }
            "hslider:dock-hide-speed" => {
                let speed = lerp(0.25, 3.0);
                ("dock_autohide_animation_ms", serde_json::json!((240.0 / speed).round() as u64),
                 format!("Auto-hide speed {:.2}\u{d7} (live)", speed))
            }
            "hslider:dock-bounce-speed" => {
                let speed = lerp(0.25, 3.0);
                ("dock_bounce_ms", serde_json::json!((600.0 / speed).round() as u64),
                 format!("Bounce speed {:.2}\u{d7} (live)", speed))
            }
            _ => return false,
        };
        self.metrics_override_set(key, value.clone());
        self.status = status;
        println!("SETTINGS_MOTION_SLIDER action={} {}={}", action, key, value);
        self.theme.poll();
        self.draw();
        true
    }

    fn host_slider_apply(&mut self, action: &str, track_x: i32, track_w: i32, px: i32) {
        // v0.0.231: sliders apply on a worker thread
        // (silent completion, error surfaces) and
        // update the snap optimistically so the knob
        // tracks the pointer without subprocess paint.
        let frac = ((px - track_x) as f64 / track_w.max(1) as f64).clamp(0.0, 1.0);
        // v0.1.4 animation/Dock sliders: shared metrics tokens,
        // written live (the Dock and every shell component poll
        // metrics.toml), no subprocess. Speeds invert into the
        // duration tokens here, in one place.
        if self.motion_slider_apply(action, frac) {
            return;
        }
        let pct = (frac * 100.0).round() as i32;
        let (what, value): (&str, i32) = if action == "hslider:kb-delay" {
            ("Key repeat delay", 100 + (frac * 900.0).round() as i32)
        } else if action == "hslider:kb-rate" {
            ("Key repeat rate", 5 + (frac * 55.0).round() as i32)
        } else if action == "hslider:pointer-speed" {
            ("Pointer speed", 50 + (frac * 150.0).round() as i32)
        } else if action == "hslider:dblclick" {
            ("Double-click interval",
             200 + (frac * 700.0).round() as i32)
        } else if action == "hslider:accel-speed" {
            ("Acceleration speed", (frac * 200.0).round() as i32 - 100)
        } else if action == "hslider:charge-limit" {
            ("Charge limit", 50 + (frac * 50.0).round() as i32)
        } else if action == "hslider:balance" {
            ("Balance", (frac * 200.0).round() as i32 - 100)
        } else if action == "hslider:input-volume" {
            ("Input volume", pct)
        } else if action == "hslider:brightness" {
            ("Brightness", pct.max(1))
        } else if action.starts_with("hslider:app-vol:") {
            ("App volume", pct)
        } else {
            ("Output volume", pct)
        };
        if let Some(snap) = &mut self.host_snap {
            match action {
                "hslider:volume" => snap.snd_vol = Some(pct),
                "hslider:input-volume" => snap.in_vol = Some(pct),
                "hslider:brightness" => snap.brightness = Some(pct.max(1)),
                "hslider:accel-speed" =>
                    snap.accel_speed = Some(value as f64 / 100.0),
                "hslider:charge-limit" =>
                    snap.charge_limit = Some(value),
                "hslider:balance" => {
                    if let Some(d) = snap.sinks.iter_mut()
                        .find(|d| d.is_default)
                    {
                        let vol = snap.snd_vol.unwrap_or(50);
                        let (l, r) = markhor_core::balance_volumes(
                            vol, value);
                        if d.channels.len() >= 2 {
                            d.channels[0] = l;
                            d.channels[1] = r;
                        }
                    }
                }
                _ => {
                    if let Some(id) = action.strip_prefix("hslider:app-vol:") {
                        if let Some(a) = snap.snd_apps.iter_mut()
                            .find(|a| a.id == id)
                        {
                            a.volume = pct;
                        }
                    }
                }
            }
        }
        // v0.0.232 local-token sliders write their config
        // immediately (the worker applies xset/xinput).
        match action {
            "hslider:kb-delay" => self.cfg_set("keyboard.toml",
                "repeat_delay", serde_json::json!(value)),
            "hslider:kb-rate" => self.cfg_set("keyboard.toml",
                "repeat_rate", serde_json::json!(value)),
            "hslider:pointer-speed" => self.metrics_override_set(
                "pointer_speed",
                serde_json::json!(value as f64 / 100.0)),
            "hslider:dblclick" => self.metrics_override_set(
                "double_click_ms", serde_json::json!(value)),
            "hslider:charge-limit" => {
                // Auth prompt must not fire per drag tick:
                // commit on release (charge_limit_commit).
                self.charge_pending = Some(value);
            }
            _ => {}
        }
        let act = action.to_string();
        let tx = self.job_tx.clone();
        let what_s = what.to_string();
        std::thread::spawn(move || {
            let result = if act == "hslider:volume" {
                markhor_core::sound_set_volume(pct)
            } else if act == "hslider:input-volume" {
                markhor_core::sound_set_input_volume(pct)
            } else if act == "hslider:balance" {
                markhor_core::sound_set_balance(value)
            } else if act == "hslider:brightness" {
                markhor_core::brightness_set(pct.max(1))
            } else if let Some(id) = act.strip_prefix("hslider:app-vol:") {
                markhor_core::sound_set_app_volume(id, pct)
            } else if act == "hslider:kb-delay"
                || act == "hslider:kb-rate"
            {
                let kv = markhor_core::read_toml_json(
                    &markhor_core::config_file("keyboard.toml"));
                let delay = kv.get("repeat_delay")
                    .and_then(|v| v.as_i64()).unwrap_or(500);
                let rate = kv.get("repeat_rate")
                    .and_then(|v| v.as_i64()).unwrap_or(30);
                run_cmd("xset", &["r", "rate",
                    &delay.to_string(), &rate.to_string()])
                    .map(|_| String::new())
            } else if act == "hslider:pointer-speed" {
                let num = (value as f64 / 100.0 * 20.0).round() as i32;
                run_cmd("xset", &["m", &format!("{}/20", num), "4"])
                    .map(|_| String::new())
            } else if act == "hslider:dblclick"
                || act == "hslider:charge-limit"
            {
                Ok(String::new())
            } else if act == "hslider:accel-speed" {
                let pointers = run_cmd("xinput", &["list"])
                    .map(|o| parse_xinput_pointers(&o))
                    .unwrap_or_default();
                if pointers.is_empty() {
                    Err("no pointer devices reported".into())
                } else {
                    let sp = format!("{:.2}", value as f64 / 100.0);
                    let mut applied = 0usize;
                    for (id, _) in &pointers {
                        if run_cmd("xinput", &["set-prop", id,
                            "libinput Accel Speed", &sp]).is_ok()
                        {
                            applied += 1;
                        }
                    }
                    if applied > 0 {
                        let path = markhor_core::config_file("mouse.toml");
                        let mut cur = markhor_core::read_toml_json(&path);
                        if let Some(obj) = cur.as_object_mut() {
                            obj.insert("accel_speed".into(),
                                serde_json::json!(
                                    value as f64 / 100.0));
                        }
                        let _ = markhor_core::write_toml_json(&path, &cur);
                        Ok(String::new())
                    } else {
                        Err("no device accepted the property".into())
                    }
                }
            } else {
                Err("unknown slider".into())
            };
            let _ = tx.send(HostJobResult {
                action: act, what: what_s, result,
                refresh: None, silent: true,
                clear_wifi_pw: false, disp: None,
            });
        });
        self.status = if action == "hslider:kb-delay" {
            format!("Key repeat delay {} ms (xset applied, saved)",
                value)
        } else if action == "hslider:kb-rate" {
            format!("Key repeat rate {}/s (xset applied, saved)", value)
        } else if action == "hslider:pointer-speed" {
            format!("Pointer speed {:.2}× (xset applied, saved)",
                value as f64 / 100.0)
        } else if action == "hslider:dblclick" {
            format!("Double-click interval {} ms (live)", value)
        } else if action == "hslider:accel-speed" {
            format!("Acceleration speed {:.2} (xinput, saved)",
                value as f64 / 100.0)
        } else if action == "hslider:charge-limit" {
            format!("Charge limit {}% (release to apply)", value)
        } else if action == "hslider:balance" {
            format!("Balance {}", if value == 0 { "centre".to_string() }
                else if value < 0 { format!("{}% left", -value) }
                else { format!("{}% right", value) })
        } else {
            format!("{} {}%", what, value)
        };
        self.host_epoch = self.host_epoch.wrapping_add(1);
        let line = format!("SETTINGS_ACTION action={} value={} status={:?}",
            action, value, self.status);
        self.host_log(line);
        self.draw();
    }

    /// Charge-limit slider commit on release: one
    /// pkexec tee to the sysfs threshold (auth once).
    fn charge_limit_commit(&mut self) {
        let Some(limit) = self.charge_pending.take() else { return };
        let path = self.host_snap.as_ref()
            .map(|s| s.charge_limit_path.clone())
            .unwrap_or_default();
        if path.is_empty() {
            self.status =
                "Charge limit is not supported by this battery".into();
            return;
        }
        self.host_async("hslider:charge-limit",
            &format!("Charge limit {}%", limit),
            Some("battery"), None, move || {
                let mut child = std::process::Command::new("pkexec")
                    .args(["tee", &path])
                    .stdin(std::process::Stdio::piped())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::piped())
                    .spawn()
                    .map_err(|e| format!(
                        "administrator authentication is not                          available: {}", e))?;
                use std::io::Write;
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(
                        format!("{}\n", limit).as_bytes());
                }
                let o = child.wait_with_output().map_err(|e|
                    format!("writing charge limit failed: {}", e))?;
                if o.status.success() {
                    Ok(format!("charging stops at {}%", limit))
                } else {
                    Err(format!("writing charge limit failed: {}",
                        String::from_utf8_lossy(&o.stderr).trim()))
                }
            });
    }

    /// Per-loop tick: motion preview animation,
    /// display revert countdown, Date & Time clock.
    fn host_tick(&mut self) {
        self.host_poll();
        if let Some(disp) = self.disp_confirm.clone() {
            let deadline = disp.deadline;
            let now = std::time::Instant::now();
            if now >= deadline {
                self.disp_confirm = None;
                let _ = std::process::Command::new("xrandr")
                    .args(&disp.revert_args).status();
                self.status = format!(
                    "Reverted to {} (not confirmed in 15s)",
                    disp.revert_label);
                self.snap_request("displays", true);
                self.host_log(format!(
                    "SETTINGS_ACTION action=host:disp-revert-timeout status={:?}",
                    self.status));
                self.host_epoch = self.host_epoch.wrapping_add(1);
                self.draw();
                return;
            }
            let secs = deadline.duration_since(now).as_secs() as i64;
            if secs != self.disp_confirm_secs {
                self.disp_confirm_secs = secs;
                self.host_epoch = self.host_epoch.wrapping_add(1);
                self.draw();
                return;
            }
        }
        let animating = self.page == "motion" && !self.theme.metrics.reduce_motion
            && self.modal.is_none();
        let clock = self.page == "date-time" && self.modal.is_none();
        if (animating && self.host_last_tick.elapsed().as_millis() >= 33)
            || (clock && self.host_last_tick.elapsed().as_millis() >= 1000)
        {
            self.host_last_tick = std::time::Instant::now();
            self.host_epoch = self.host_epoch.wrapping_add(1);
            self.draw();
        }
    }

    fn dispatch(&mut self, action: &str) {
        // v0.0.40: record the row strip this action may repaint
        // (see pending_dirty). Keybind reset rewrites every row.
        self.pending_dirty = if action.starts_with("page:")
            || matches!(action, "field:search" | "about" | "focus-search" | "copy-status")
        {
            // Navigation/search actions repaint via the snapshot
            // diff (or not at all); no content strip is dirty.
            None
        } else if action == "keybind-reset" || action.starts_with("login-") {
            // 0.1.2: a login action repaints the preview AND
            // every row under it (a preset changes most values);
            // dirtying only the clicked strip left the page
            // showing the old preset — caught in the v0.1.2 shot.
            Some((0, self.h))
        } else {
            self.hits
                .iter()
                .find(|hh| hh.action == action)
                .map(|hh| (hh.y, hh.h))
        };
        self.dispatch_inner(action);
        self.pending_dirty = None;
    }

    fn dispatch_inner(&mut self, action: &str) {
        // v0.0.212: selection-modal openers. The old
        // cycler/chip controls now open the preview
        // modal; Apply re-dispatches the write action.
        if let Some(rest) = action.strip_prefix("modal:") {
            match rest {
                "font" => self.open_modal(ModalKind::FontFamily, None, false),
                // v0.0.229: wallpaper has its own page.
                "wallpaper" | "wallpaper-own" => {
                    self.page = "wallpaper".into();
                    self.content_scroll = 0;
                    self.wp_refresh_context();
                    self.draw();
                }
                "icon-theme" => self.open_modal(ModalKind::IconTheme, None, false),
                "mode" => self.open_modal(ModalKind::ThemeMode, None, false),
                "colour-mode" => self.open_modal(ModalKind::ColourMode, None, false),
                "cursor-theme" => self.open_modal(ModalKind::CursorTheme, None, false),
                "minfx" => self.open_modal(ModalKind::MinimiseEffect, None, false),
                "perf" => self.open_modal(ModalKind::PerformanceMode, None, false),
                "kb-layout" => self.open_modal(ModalKind::KeyboardLayout, None, false),
                "kb-variant" => {
                    let layout = markhor_core::read_toml_json(
                        &markhor_core::config_file("keyboard.toml"))
                        .get("layout").and_then(|v| v.as_str())
                        .unwrap_or("us").to_string();
                    self.open_modal(ModalKind::KeyboardVariant(layout), None, false)
                }
                "sound-sink" => self.open_modal(ModalKind::SoundSink, None, false),
                "sound-source" => self.open_modal(ModalKind::SoundSource, None, false),
                "sound-port-out" => self.open_modal(ModalKind::SoundPort(true), None, false),
                "sound-port-in" => self.open_modal(ModalKind::SoundPort(false), None, false),
                "alert-sound" => self.open_modal(ModalKind::AlertSound, None, false),
                "timezone" => self.open_modal(ModalKind::Timezone, None, false),
                "locale" => self.open_modal(ModalKind::Locale, None, false),
                "printer" => self.open_modal(ModalKind::Printer, None, false),
                "power-profile" => self.open_modal(ModalKind::PowerProfile, None, false),
                "accel-profile" => self.open_modal(ModalKind::AccelProfile, None, false),
                "proxy-mode" => self.open_modal(ModalKind::ProxyMode, None, false),
                "caps-remap" => self.open_modal(ModalKind::CapsRemap, None, false),
                _ => {
                    if let Some(cat) = rest.strip_prefix("defapp:") {
                        self.open_modal(
                            ModalKind::DefaultApp(cat.to_string()), None, false);
                    } else if let Some(out) = rest.strip_prefix("display-mode:") {
                        self.open_modal(
                            ModalKind::DisplayMode(out.to_string()), None, false);
                    } else if let Some(out) = rest.strip_prefix("display-rotation:") {
                        self.open_modal(
                            ModalKind::DisplayRotation(out.to_string()), None, false);
                    } else if let Some(out) = rest.strip_prefix("display-arrange:") {
                        self.open_modal(
                            ModalKind::DisplayArrange(out.to_string()), None, false);
                    } else if let Some(u) = rest.strip_prefix("user-type:") {
                        self.open_modal(
                            ModalKind::UserType(u.to_string()), None, false);
                    } else if let Some(dev) = rest.strip_prefix("format:") {
                        let refusal = self.host_snap.as_ref()
                            .and_then(|s| s.disks.iter()
                                .find(|d| format!("/dev/{}", d.name) == dev)
                                .map(|d| format_refusal(&s.disks, d)))
                            .unwrap_or_else(|| Some(
                                "not in the current disk list".into()));
                        if let Some(why) = refusal {
                            self.status = format!(
                                "Refused: {} is {}", dev, why);
                            self.draw();
                        } else {
                            self.open_modal(
                                ModalKind::FormatFs(dev.to_string()),
                                None, false);
                        }
                    } else if let Some(c) = rest.strip_prefix("corner:") {
                        self.open_modal(
                            ModalKind::HotEdge(c.to_string()), None, false);
                    } else if let Some(k) = rest.strip_prefix("login:") {
                        self.open_modal(
                            ModalKind::Login(k.to_string()), None, false);
                    }
                }
            }
            return;
        }
        if action.starts_with("host:") || action.starts_with("host-field:")
            || action.starts_with("hslider:") {
            self.host_dispatch(action);
            return;
        }
        if action == "field:search" {
            self.focus_search = true;
            self.draw();
            return;
        }
        if action == "about" {
            self.page = "about".into(); self.content_scroll = 0; self.draw(); return;
        }
        if action == "focus-search" {
            self.focus_search = true; self.draw(); return;
        }
        if action == "about:licence" || action == "about:credits" {
            let candidates: &[&str] = if action == "about:licence" {
                &["/usr/share/markhor/licences/GPL-3.0.txt",
                  "/usr/share/doc/markhor/GPL-3.0.txt",
                  "/usr/share/common-licenses/GPL-3",
                  "assets/licences/GPL-3.0.txt", "LICENSE"]
            } else {
                &["/usr/share/markhor/THIRD_PARTY.md",
                  "/usr/share/doc/markhor/THIRD_PARTY.md",
                  "/usr/share/markhor/licences/RUST-DEPENDENCIES.md",
                  "THIRD_PARTY.md"]
            };
            match candidates.iter().find(|p| std::path::Path::new(p).is_file()) {
                Some(p) => {
                    let _ = std::process::Command::new("xdg-open").arg(p).spawn();
                    self.status = format!("Opened {}", p);
                }
                None => self.status =
                    "Licence file not found in this installation".into(),
            }
        } else if action == "about:copy-report" {
            let info = self.about_info();
            let report = system_report(&info, &self.theme.theme.clone());
            self.clip.set_text(&self.conn, &report);
            self.status = "System report copied to clipboard".into();
            println!("SETTINGS_ABOUT_REPORT copied bytes={}", report.len());
            self.draw();
            return;
        }
        if action == "copy-status" {
            let text = if self.status.is_empty() {
                self.page.clone()
            } else if self.status_detail.is_empty() {
                self.status.clone()
            } else {
                format!("{}\nDetails: {}", self.status, self.status_detail)
            };
            self.clip.set_text(&self.conn, &text);
            return;
        }
        if action.starts_with("login-") && self.login_dispatch(action) {
            return;
        }
        if action.starts_with("wp:") {
            self.wp_dispatch(action);
            return;
        }
        if action.starts_with("te-") {
            self.te_dispatch(action);
            self.theme.poll();
            self.draw();
            return;
        }
        if let Some(f) = action.strip_prefix("wallpaper:set:") {
            // v0.0.229: same store the desktop reads.
            let spec = markhor_theme::wallpaper::Spec::image(f);
            let _ = markhor_theme::wallpaper::Store::load().apply(
                spec,
                markhor_theme::wallpaper::Scope::AllSpaces,
                self.wp_space,
            );
            let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "reload-wallpaper"}));
            self.status = format!("Wallpaper {}",
                markhor_core::names::wallpaper_friendly(f));
            println!("SETTINGS_WALLPAPER {}", f);
            self.draw();
            return;
        }
        if action == "update:check" {
            self.update_status = "Checking for updates\u{2026}".into();
            self.host_async(action, "Check for updates", None, None,
                move || check_updates().map(|v| v.join("\n")));
            self.draw();
            return;
        }
        if action == "update:store" {
            markhor_core::apps::launch(&["markhor-store".into(), "--updates".into()]);
            return;
        }
        if let Some(val) = action.strip_prefix("motion-scale:") {
            if let Ok(v) = val.parse::<f64>() {
                let v = v.clamp(0.5, 2.0);
                self.metrics_override_set("animation_scale", serde_json::json!(v));
                self.status = format!("Animation speed {:.2}×", 1.0 / v);
            }
        } else if let Some(val) = action.strip_prefix("frame-fps:") {
            if let Ok(fps) = val.parse::<u32>() {
                let fps = fps.clamp(10, 240);
                self.metrics_override_set("frame_fps", serde_json::json!(fps));
                self.status = format!("Frame rate {} fps", fps);
                println!("SETTINGS_FRAME_FPS {}", fps);
            }
        } else if let Some(val) = action.strip_prefix("perf-mode:") {
            if ["auto", "full", "reduced"].contains(&val) {
                self.metrics_override_set("performance_mode", serde_json::json!(val));
                self.status = format!("Performance: {}", match val {
                    "full" => "Full", "reduced" => "Reduced", _ => "Auto",
                });
                println!("SETTINGS_PERF_MODE {}", val);
            }
        } else if action == "motion-enabled" {
            let cur = Theme::load().metrics().animations_enabled;
            self.metrics_override_set("animations_enabled", serde_json::json!(!cur));
            self.status = format!("Animations {}", if !cur { "on" } else { "off \u{2014} transitions are instant" });
            println!("SETTINGS_ANIMATIONS {}", !cur);
        } else if action == "dock-bounce" {
            let cur = Theme::load().metrics().dock_bounce;
            self.metrics_override_set("dock_bounce", serde_json::json!(!cur));
            self.status = format!("Launch bounce {}", if !cur { "on" } else { "off" });
            println!("SETTINGS_DOCK_BOUNCE {}", !cur);
        } else if action == "motion-reduce" {
            let cur = Theme::load().metrics().reduce_motion;
            self.metrics_override_set("reduce_motion", serde_json::json!(!cur));
            self.status = format!("Reduce Motion {}", if !cur { "on" } else { "off" });
        } else if matches!(action, "a11y-transparency" | "a11y-contrast" | "a11y-differentiate") {
            // v0.0.154 Accessibility tokens (metrics.toml,
            // live via LiveTheme in every component).
            let mm = Theme::load().metrics();
            let (key, cur, label) = match action {
                "a11y-transparency" => ("reduce_transparency", mm.reduce_transparency, "Reduce Transparency"),
                "a11y-contrast" => ("increase_contrast", mm.increase_contrast, "Increase Contrast"),
                _ => ("differentiate_without_colour", mm.differentiate_without_colour, "Differentiate Without Colour"),
            };
            self.metrics_override_set(key, serde_json::json!(!cur));
            self.status = format!("{} {}", label, if !cur { "on" } else { "off" });
            println!("SETTINGS_A11Y {} {}", key, !cur);
        } else if let Some(page) = action.strip_prefix("page:") {
            self.page = page.to_string();
            self.content_scroll = 0;
            if page == "wallpaper" {
                self.wp_refresh_context();
            }
            // v0.0.231: deepened host pages collect
            // their HostSnap on entry (worker thread).
            self.snap_request(page, false);
            println!("SETTINGS_PAGE {}", page);
            self.draw();
            return;
        }
        if let Some(name) = action.strip_prefix("preset:") {
            let (mode, accent, wallpaper) = match name {
                "Aurora Light" => ("light", "#0071e3", "aurora-light.png"),
                "Aurora Dark" => ("dark", "#0a84ff", "aurora-dark.png"),
                "Graphite" => ("dark", "#8e8e93", "aurora-dark.png"),
                "Rose" => ("light", "#ff375f", "aurora-light.png"),
                "Forest" => ("light", "#30d158", "aurora-light.png"),
                _ => ("dark", "#bf5af2", "aurora-dark.png"), // Midnight
            };
            let mut t = Theme::load();
            t.mode = mode.to_string();
            t.colors.accent = accent.to_string();
            t.colors.selection = accent.to_string();
            let _ = t.save();
            // Mode drives the derived palette; re-apply accent after.
            let _ = Theme::set_mode(mode);
            let mut t2 = Theme::load();
            t2.colors.accent = accent.to_string();
            t2.colors.selection = accent.to_string();
            let _ = t2.save();
            // A preset is an explicit theme choice, so it
            // also sets its Aurora wallpaper — through
            // the store, for all Places, and says so.
            let _ = markhor_theme::wallpaper::Store::load().apply(
                markhor_theme::wallpaper::Spec::image(wallpaper),
                markhor_theme::wallpaper::Scope::AllSpaces,
                self.wp_space,
            );
            let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "reload-wallpaper"}));
            self.status = format!("Theme {} applied (wallpaper {})",
                name, markhor_core::names::wallpaper_friendly(wallpaper));
        } else if let Some(mode) = action.strip_prefix("mode:") {
            let _ = Theme::set_mode(mode);
            self.status = format!("Appearance set to {}", match mode {
                "dark" => "Dark",
                "high-contrast" => "High Contrast",
                _ => "Light",
            });
        } else if action == "accent-custom" {
            let cur = Theme::load().colors.accent;
            let out = std::process::Command::new("markhor-portal")
                .args(["--colour", "Accent colour", &cur])
                .output();
            let picked = out.ok().and_then(|o| {
                String::from_utf8_lossy(&o.stdout).lines()
                    .find_map(|l| l.strip_prefix("SHEET_RESULT ")
                        .map(|v| v.trim().to_string()))
            }).filter(|v| v.len() == 7 && v.starts_with('#'));
            match picked {
                Some(hex) => {
                    let mut t = Theme::load();
                    t.colors.accent = hex.clone();
                    t.colors.selection = hex.clone();
                    let _ = t.save();
                    self.status = format!("Accent colour {}", hex);
                    println!("SETTINGS_ACCENT_CUSTOM {}", hex);
                }
                None => self.status = "Accent unchanged".into(),
            }
        } else if let Some(hex) = action.strip_prefix("accent:") {
            let mut t = Theme::load();
            t.colors.accent = hex.to_string();
            t.colors.selection = hex.to_string();
            let _ = t.save();
            self.status = format!("Accent colour {}", hex);
        } else if let Some(v) = action.strip_prefix("textaa:") {
            if ["system", "gray", "subpixel", "none"].contains(&v) {
                self.metrics_override_set("text_antialias", serde_json::json!(v));
                self.status = format!("Text smoothing: {}", match v {
                    "gray" => "Gray", "subpixel" => "Subpixel",
                    "none" => "None", _ => "System",
                });
                println!("SETTINGS_TEXT_ANTIALIAS {}", v);
            }
        } else if let Some(v) = action.strip_prefix("texthint:") {
            if ["system", "none", "slight", "medium", "full"].contains(&v) {
                self.metrics_override_set("text_hinting", serde_json::json!(v));
                self.status = format!("Text hinting: {}", v);
                println!("SETTINGS_TEXT_HINTING {}", v);
            }
        } else if let Some(v) = action.strip_prefix("textsub:") {
            if ["rgb", "bgr", "vrgb", "vbgr"].contains(&v) {
                self.metrics_override_set("text_subpixel_order", serde_json::json!(v));
                self.status = format!("Subpixel order: {}", v.to_uppercase());
                println!("SETTINGS_TEXT_SUBPIXEL {}", v);
            }
        } else if let Some(d) = action.strip_prefix("font:") {
            let cur = Theme::load().metrics().font_size as i32;
            let next = (cur + if d == "+" { 1 } else { -1 }).clamp(10, 20);
            self.metrics_override_set("font_size", serde_json::json!(next as f64));
            self.status = format!("Text size {} pt", next);
        } else if let Some(mode) = action.strip_prefix("compmode:") {
            // Item I5: wm.toml comp_mode, read by markhor-wm at start.
            let mode = mode.to_string();
            self.cfg_set("wm.toml", "comp_mode", serde_json::json!(mode));
            self.status = format!("Compositing {} — applies at next login",
                match mode.as_str() {
                    "on" => "On", "off" => "Off", _ => "Auto",
                });
            println!("SETTINGS_COMP_MODE {}", mode);
        } else if let Some(prof) = action.strip_prefix("termprof:") {
            let prof = prof.to_string();
            self.cfg_set("terminal.toml", "profile", serde_json::json!(prof));
            let applied = self.apply_terminal_from_config();
            self.status = if applied.is_empty() {
                "Terminal profile template not found".into()
            } else {
                format!("Terminal profile {} applied (new terminals use it)", applied)
            };
        } else if action == "termmenu" {
            // v0.0.54: terminal.toml show_menubar (macOS default off).
            let cur = markhor_core::read_toml_json(&markhor_core::config_file("terminal.toml"))
                .get("show_menubar")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            self.cfg_set("terminal.toml", "show_menubar", serde_json::json!(!cur));
            let applied = self.apply_terminal_from_config();
            self.status = if applied.is_empty() {
                "Terminal profile template not found".into()
            } else {
                format!(
                    "Terminal menu bar {} (new terminals use it)",
                    if !cur { "shown" } else { "hidden" }
                )
            };
            println!("SETTINGS_TERMINAL_MENUBAR {}", !cur);
        } else if action == "createlauncher" {
            let _ = std::process::Command::new("markhor-launcher").arg("create").spawn();
            self.status = "Launcher editor opened".into();
            println!("SETTINGS_CREATE_LAUNCHER");
        } else if let Some(name) = action.strip_prefix("fontfamily:set:") {
            // v0.0.212 modal Apply: same metrics
            // font_family write the cycler made.
            let name = name.to_string();
            self.metrics_override_set("font_family", serde_json::json!(name));
            self.status = format!("Font {} — shell and GTK apps follow via the theme daemon", name);
            println!("SETTINGS_FONT_FAMILY {}", name);
        } else if action == "fontfamily:cycle" {
            // Item P4: cycle to the next installed family.
            let fams = installed_font_families();
            if fams.is_empty() {
                self.status = "fontconfig reported no families".into();
            } else {
                let cur = Theme::load().metrics().font_family;
                let idx = fams.iter().position(|f| *f == cur).map(|i| i + 1).unwrap_or(0) % fams.len();
                let next = fams[idx].clone();
                self.metrics_override_set("font_family", serde_json::json!(next));
                self.status = format!("Font {} — shell and GTK apps follow via the theme daemon", next);
                println!("SETTINGS_FONT_FAMILY {}", next);
            }
        } else if action == "termblink" {
            let cur = markhor_core::read_toml_json(
                &markhor_core::config_file("terminal.toml"))
                .get("cursor_blink").and_then(|v| v.as_bool())
                .unwrap_or(true);
            self.cfg_set("terminal.toml", "cursor_blink",
                serde_json::json!(!cur));
            self.status = format!("Terminal cursor blink {}",
                if !cur { "on" } else { "off" });
        } else if action.starts_with("termpad:") {
            let cur = markhor_core::read_toml_json(
                &markhor_core::config_file("terminal.toml"))
                .get("padding_px").and_then(|v| v.as_i64())
                .unwrap_or(10);
            let next = (cur + if action.ends_with('+') { 2 } else { -2 })
                .clamp(0, 32);
            self.cfg_set("terminal.toml", "padding_px",
                serde_json::json!(next));
            self.status = format!("Terminal padding {} px", next);
        } else if action == "gtkfollow" {
            let cur = self.theme.metrics.gtk_follow_theme;
            self.metrics_override_set("gtk_follow_theme", serde_json::json!(!cur));
            self.status = format!("GTK apps {}",
                if !cur { "now follow the Markhor theme" }
                else { "back on stock Adwaita (escape hatch)" });
            println!("SETTINGS_GTK_FOLLOW {}", !cur);
        } else if action == "macicons" {
            // Item P6: mac-style icon remap preference.
            let cur = Theme::load().metrics().mac_style_icons;
            self.metrics_override_set("mac_style_icons", serde_json::json!(!cur));
            self.status = format!("Mac-style icons {}", if !cur { "on — Linux apps wear mac-style glyphs" } else { "off — native app icons" });
            println!("SETTINGS_MAC_ICONS {}", !cur);
        } else if let Some(name) = action.strip_prefix("cursortheme:") {
            let mut t = Theme::load();
            t.cursor_theme = name.to_string();
            let label = t.cursor_theme.clone();
            let _ = t.save();
            self.status = format!("Cursor theme {} — applied live",
                markhor_core::names::theme_friendly(&label));
            println!("SETTINGS_CURSOR_THEME {}", label);
        } else if action.starts_with("cursor-size:") {
            let mut t = Theme::load();
            let next = (t.cursor_size + if action.ends_with('+') { 4 } else { -4 }).clamp(16, 48);
            t.cursor_size = next;
            let _ = t.save();
            self.status = format!("Cursor size {} px — applied live", next);
            println!("SETTINGS_CURSOR_SIZE {}", next);
        } else if let Some(file) = action.strip_prefix("loginitem:")
            .filter(|f| *f == "markhor-polkit-agent.desktop"
                || *f == "lxpolkit.desktop")
        {
            let _ = file;
            self.status = "The authentication agent is managed \
                by Markhor and always on".into();
        } else if let Some(file) = action.strip_prefix("loginitem:") {
            // v0.0.155 Login Items toggle (user shadow copy).
            let entries = markhor_session::autostart_entries();
            if let Some(e) = entries.iter().find(|e| e.file == file) {
                if let Some(why) = &e.hidden_reason {
                    // v0.0.234: hidden items never launch
                    // in Markhor; toggling must not claim
                    // "will start" or write a shadow.
                    self.status = format!(
                        "{} stays hidden in Markhor ({})", e.label, why);
                    println!("SETTINGS_LOGIN_ITEM_HIDDEN {} {}", e.file, why);
                } else {
                let home = std::path::PathBuf::from(
                    std::env::var("HOME").unwrap_or_default());
                match markhor_session::set_autostart_enabled(&home, e, !e.enabled) {
                    Ok(()) => {
                        self.status = format!("{} {} at login", e.label,
                            if !e.enabled { "will start" } else { "will not start" });
                        println!("SETTINGS_LOGIN_ITEM {} {}", e.file, !e.enabled);
                    }
                    Err(err) => self.status = format!("Login item write failed: {}", err),
                }
                }
            }
        } else if let Some(rest) = action.strip_prefix("defapp-set:") {
            // v0.0.212 modal Apply: same mimeapps.list
            // write the cycler made, for the picked app.
            if let Some((cat, app_id)) = rest.split_once(':') {
                if let Some((_, label, mimes)) = DEFAULT_APP_CATEGORIES
                    .iter().find(|(c, _, _)| *c == cat)
                {
                    let home = std::path::PathBuf::from(
                        std::env::var("HOME").unwrap_or_default());
                    let path = markhor_core::apps::mimeapps_path_in(&home);
                    let app = default_app_candidates(mimes).into_iter()
                        .find(|a| a.id == app_id);
                    let name = app.as_ref().map(|a| a.name.clone())
                        .unwrap_or_else(|| app_id.to_string());
                    let claimed = app.as_ref()
                        .map(|a| claimed_mimes(cat, mimes, &a.mime_types))
                        .unwrap_or_else(|| mimes.to_vec());
                    match markhor_core::apps::set_default_apps_in(
                        &path, &claimed, &format!("{}.desktop", app_id))
                    {
                        Ok(()) => {
                            self.status = format!("Default {}: {}", label, name);
                            println!("SETTINGS_DEFAPP {} {}", cat, app_id);
                        }
                        Err(err) => self.status =
                            format!("mimeapps.list write failed: {}", err),
                    }
                }
            }
        } else if let Some(cat) = action.strip_prefix("defapp:") {
            // v0.0.155 Default Apps cycle -> mimeapps.list.
            if let Some((_, label, mimes)) = DEFAULT_APP_CATEGORIES
                .iter().find(|(c, _, _)| *c == cat)
            {
                let cands = default_app_candidates(mimes);
                if cands.is_empty() {
                    self.status = format!("No installed app declares {} types", label);
                } else {
                    let home = std::path::PathBuf::from(
                        std::env::var("HOME").unwrap_or_default());
                    let path = markhor_core::apps::mimeapps_path_in(&home);
                    let cur = markhor_core::apps::default_app_id_in(&path, mimes[0]);
                    let idx = cur.as_deref()
                        .and_then(|id| cands.iter()
                            .position(|a| format!("{}.desktop", a.id) == id))
                        .map(|i| (i + 1) % cands.len())
                        .unwrap_or(0);
                    let next = &cands[idx];
                    match markhor_core::apps::set_default_apps_in(
                        &path, &claimed_mimes(cat, mimes, &next.mime_types),
                        &format!("{}.desktop", next.id))
                    {
                        Ok(()) => {
                            self.status = format!("Default {}: {}", label, next.name);
                            println!("SETTINGS_DEFAPP {} {}", cat, next.id);
                        }
                        Err(err) => self.status =
                            format!("mimeapps.list write failed: {}", err),
                    }
                }
            }
        } else if let Some(key) = action.strip_prefix("ccmod:") {
            // v0.0.156 Control Hub module visibility.
            let path = markhor_core::config_file("control.toml");
            let mut cv = markhor_core::read_toml_json(&path);
            let cur = cv.get(key).and_then(|v| v.as_bool()).unwrap_or(true);
            if let Some(obj) = cv.as_object_mut() {
                obj.insert(key.to_string(), serde_json::json!(!cur));
            }
            let _ = markhor_core::write_toml_json(&path, &cv);
            self.status = format!("Control Hub module {} {}",
                key.trim_start_matches("show_"),
                if !cur { "shown" } else { "hidden" });
            println!("SETTINGS_CCMOD {} {}", key, !cur);
        } else if let Some(key) = action.strip_prefix("panelitem:") {
            // Item P7: menu-bar item visibility (panel.toml).
            let path = markhor_core::config_file("panel.toml");
            let mut pv = markhor_core::read_toml_json(&path);
            let cur = pv.get(key).and_then(|v| v.as_bool()).unwrap_or(matches!(key, "show_battery" | "show_wifi" | "show_bluetooth" | "show_sound" | "show_spotlight" | "show_control_center"));
            if let Some(obj) = pv.as_object_mut() {
                obj.insert(key.to_string(), serde_json::json!(!cur));
            }
            let _ = markhor_core::write_toml_json(&path, &pv);
            self.status = format!("Menu bar item {} {}", key, if !cur { "shown" } else { "hidden" });
            println!("SETTINGS_PANEL_ITEM {} {}", key, !cur);
        } else if let Some(f) = action.strip_prefix("panelclock:") {
            self.cfg_set("panel.toml", "clock_24h", serde_json::json!(f == "24"));
            self.status = format!("Clock format {}-hour", f);
        } else if action.starts_with("panelalpha:") {
            // Item P4: menu-bar opacity stepper. From the Theme
            // sentinel (0) the first step lands on 0.85.
            if action == "panelalpha:theme" {
                self.metrics_override_set("panel_alpha", serde_json::json!(0.0));
                self.status = "Menu bar opacity: theme".into();
                return;
            }
            let cur = Theme::load().metrics().panel_alpha;
            let base = if cur > 0.0 { cur } else { 0.85 };
            let next = (base + if action.ends_with('+') { 0.05 } else { -0.05 }).clamp(0.45, 1.0);
            self.metrics_override_set("panel_alpha", serde_json::json!(next));
            self.status = format!("Menu bar opacity {}%", (next * 100.0).round() as i32);
            println!("SETTINGS_PANEL_ALPHA {}", next);
        } else if let Some(name) = action.strip_prefix("icontheme:") {
            let mut t = Theme::load();
            t.icon_theme = name.to_string();
            let label = t.icon_theme.clone();
            let _ = t.save();
            self.status = format!("Icon theme {} — Dock and Markpad re-render live",
                markhor_core::names::theme_friendly(&label));
        } else if action == "wallpaper:next" {
            let cur = markhor_theme::wallpaper::Store::load()
                .effective_default(&Theme::load());
            let next = if cur.image_file().map(|f| f.contains("dark")).unwrap_or(false) {
                "aurora-light.png"
            } else {
                "aurora-dark.png"
            };
            let _ = markhor_theme::wallpaper::Store::load().apply(
                markhor_theme::wallpaper::Spec::image(next),
                markhor_theme::wallpaper::Scope::AllSpaces,
                self.wp_space,
            );
            let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "reload-wallpaper"}));
            self.status = format!("Wallpaper {}",
                markhor_core::names::wallpaper_friendly(next));
        } else if action == "widgets:enabled" {
            // Desktop widgets master switch (widgets.toml
            // `enabled`; markhor-widgets rebuilds live).
            self.widgets_toggle_enabled();
        } else if let Some(kind) = action.strip_prefix("widgets:kind:") {
            // One card in the widgets.toml selection.
            let _ = self.widgets_toggle_kind(kind);
        } else if action == "desktop-icons" {
            // S2-030: wm.toml desktop_icons; markhor-wm
            // re-reads it on its desktop-icon refresh.
            let cur = markhor_core::read_toml_json(&markhor_core::config_file("wm.toml"))
                .get("desktop_icons").and_then(|v| v.as_bool()).unwrap_or(true);
            self.cfg_set("wm.toml", "desktop_icons", serde_json::json!(!cur));
            self.status = format!("Desktop icons {}", if !cur { "shown" } else { "hidden" });
            println!("SETTINGS_DESKTOP_ICONS {}", !cur);
        } else if let Some(key) = action.strip_prefix("dock:") {
            let path = markhor_core::config_file("dock.toml");
            let mut dv = markhor_core::read_toml_json(&path);
            // v0.0.214: default must match the painter
            // (show_running/show_recents default true) —
            // the old false default ate the first click.
            let cur = dv.get(key).and_then(|v| v.as_bool())
                .unwrap_or_else(|| dock_default(key));
            if let Some(obj) = dv.as_object_mut() {
                obj.insert(key.to_string(), serde_json::json!(!cur));
            }
            let _ = markhor_core::write_toml_json(&path, &dv);
            self.status = format!("{} {}", match key {
                "magnification" => "Dock magnification",
                "show_running" => "Show running apps in Dock",
                "autohide" => "Automatically hide Dock",
                "reserve_space" => "Reserve space for Dock (off = floating overlay)",
                "show_recents" => "Show recent apps in Dock",
                "show_indicators" => "Show indicators for open applications",
                _ => "Dock setting",
            }, if !cur { "on" } else { "off" });
        } else if action.starts_with("dock-size:") {
            let path = markhor_core::config_file("dock.toml");
            let mut dv = markhor_core::read_toml_json(&path);
            let cur = dv.get("icon_size").and_then(|v| v.as_i64()).unwrap_or(48);
            let next = (cur + if action.ends_with('+') { 4 } else { -4 }).clamp(24, 96);
            if let Some(obj) = dv.as_object_mut() {
                obj.insert("icon_size".to_string(), serde_json::json!(next));
            }
            let _ = markhor_core::write_toml_json(&path, &dv);
            self.status = format!("Dock icon size {} px", next);
        } else if action.starts_with("vol:") {
            // pactl relative volume syntax is "+5%" / "-5%"; the
            // suffix form ("5%+") is rejected ("Invalid volume
            // specification", exit 1) — found by the item-O VPS
            // simulation proof, where a real PulseAudio server made
            // the buttons render for the first time.
            let dir = if action.ends_with('+') { "+5%" } else { "-5%" };
            match std::process::Command::new("pactl")
                .args(["set-sink-volume", "@DEFAULT_SINK@", dir])
                .status()
            {
                Ok(s) if s.success() => self.status = "Volume adjusted".into(),
                _ => self.status = "Volume couldn't be changed — the sound service reported an error.".into(),
            }
        } else if action.starts_with("mouse:") {
            let cur = self.theme.metrics.pointer_speed;
            let next = (cur + if action.ends_with('+') { 0.25 } else { -0.25 }).clamp(0.5, 2.0);
            self.metrics_override_set("pointer_speed", serde_json::json!(next));
            let num = (next * 20.0).round() as i32;
            let _ = std::process::Command::new("xset")
                .args(["m", &format!("{}/20", num), "4"])
                .status();
            self.status = format!("Pointer speed {:.2}× (xset m {}/20, re-applied at login)", next, num);
        } else if action.starts_with("dblclick:") {
            let cur = self.theme.metrics.double_click_ms;
            let next = (cur + if action.ends_with('+') { 50 } else { -50 }).clamp(200, 800);
            self.metrics_override_set("double_click_ms", serde_json::json!(next));
            self.status = format!("Double-click interval {} ms (markhor-wm, Files and GTK apps read it live)", next);
        } else if action.starts_with("resizegrab:") {
            let cur = self.theme.metrics.resize_border;
            let next = (cur + if action.ends_with('+') { 1 } else { -1 }).clamp(3, 12);
            self.metrics_override_set("resize_border", serde_json::json!(next));
            self.metrics_override_set("resize_corner", serde_json::json!(next + 9));
            self.status = format!("Window resize grab {} px edge / {} px corner (markhor-wm reads it live)", next, next + 9);
        } else if let Some(v) = action.strip_prefix("scrolldir:") {
            self.metrics_override_set("scroll_direction", serde_json::json!(v));
            self.status = format!("Scroll direction: {}", v);
        } else if action == "scrollsmooth" {
            let next = !self.theme.metrics.smooth_scrolling;
            self.metrics_override_set("smooth_scrolling", serde_json::json!(next));
            self.status = format!("Smooth scrolling {}", if next { "on" } else { "off" });
        } else if let Some(v) = action.strip_prefix("scrollbarvis:") {
            self.metrics_override_set("scrollbar_visibility", serde_json::json!(v));
            self.status = format!("Scroll bars: {} (Markhor shell and GTK apps read it live)", v);
        } else if let Some(v) = action.strip_prefix("scrollbarclick:") {
            self.metrics_override_set("scrollbar_click", serde_json::json!(v));
            self.status = format!("Click in scroll bar: jump to {} (Markhor shell and GTK apps read it live)", v);
        } else if action.starts_with("scrollspeed:") {
            let cur = self.theme.metrics.scroll_speed;
            let next = (cur + if action.ends_with('+') { 0.25 } else { -0.25 }).clamp(0.5, 2.0);
            self.metrics_override_set("scroll_speed", serde_json::json!(next));
            self.status = format!("Scroll speed {:.2}×", next);
        } else if let Some(mode) = action.strip_prefix("disp-mode:") {
            let path = markhor_core::config_file("display.toml");
            let mut cur = markhor_core::read_toml_json(&path);
            let scale = cur.get("scale").and_then(|v| v.as_f64()).unwrap_or(1.0);
            if let Some(obj) = cur.as_object_mut() {
                obj.insert("mode".into(), serde_json::json!(mode));
            }
            let _ = markhor_core::write_toml_json(&path, &cur);
            self.status = match xrandr_apply(mode, scale) {
                Ok(_) => format!("Resolution {} applied (saved for login)", markhor_core::names::resolution_friendly(mode, None)),
                Err(e) => format!("Resolution was not applied: {}", e),
            };
        } else if let Some(val) = action.strip_prefix("disp-scale:") {
            // S14-120: reciprocal xrandr scale, real exit
            // status, 15s Keep/Revert like every other
            // display change; saved only on Keep.
            let ui: f64 = val.parse().unwrap_or(1.0);
            let token = ui_scale_to_xrandr(ui);
            let old_token = markhor_core::read_toml_json(
                &markhor_core::config_file("display.toml"))
                .get("scale").and_then(|v| v.as_f64()).unwrap_or(1.0);
            let output = self.host_snap.as_ref()
                .and_then(|s| s.outputs.iter()
                    .find(|o| o.connected && o.primary)
                    .or_else(|| s.outputs.iter().find(|o| o.connected))
                    .map(|o| o.name.clone()))
                .unwrap_or_else(|| xrandr_first_output().0);
            if output.is_empty() {
                self.status = "No connected display reported — \
                    scaling not changed".into();
            } else {
                let label = format!("scaling {}%",
                    (ui * 100.0).round() as i64);
                let args: Vec<String> = vec!["--output".into(),
                    output.clone(), "--scale".into(),
                    xrandr_scale_arg(token)];
                let disp = DispConfirm {
                    label: label.clone(),
                    revert_label: format!("scaling {}%",
                        (xrandr_scale_to_ui(old_token) * 100.0).round()
                            as i64),
                    revert_args: vec!["--output".into(), output,
                        "--scale".into(), xrandr_scale_arg(old_token)],
                    save: vec![("scale".into(),
                        serde_json::json!(token))],
                    deadline: std::time::Instant::now()
                        + std::time::Duration::from_secs(15),
                };
                self.host_async(action, &label, Some("displays"),
                    Some(disp), move || {
                        run_cmd("xrandr", &args.iter()
                            .map(|s| s.as_str()).collect::<Vec<_>>())
                            .map(|_| "applied — confirm within 15s \
                                      or it reverts".into())
                    });
            }
        } else if action.starts_with("lockidle:") || action.starts_with("saveridle:") {
            let key = if action.starts_with("lockidle:") { "lock_idle_minutes" } else { "saver_idle_minutes" };
            let lv = markhor_core::read_toml_json(&markhor_core::config_file("lock.toml"));
            let cur = lv.get(key).and_then(|v| v.as_f64()).unwrap_or(0.0);
            let next = step_idle_preset(cur, action.ends_with('+'));
            self.lock_toml_set(key, serde_json::json!(next));
            let label = if next <= 0.0 { "Never".to_string() } else { format!("{} min", next as i64) };
            self.status = format!("{}: {} (markhor-session's idle watcher reads it live)", if key == "lock_idle_minutes" { "Lock after idle" } else { "Screen saver after idle" }, label);
        } else if let Some(style) = action.strip_prefix("saverstyle:") {
            if ["wallpaper", "clock"].contains(&style) {
                self.cfg_set("lock.toml", "saver_style", serde_json::json!(style));
                self.status = format!("Screen saver style: {}", style);
            }
        } else if action == "lockreqpw" {
            let lv = markhor_core::read_toml_json(&markhor_core::config_file("lock.toml"));
            let cur = lv.get("require_password").and_then(|v| v.as_bool()).unwrap_or(true);
            self.lock_toml_set("require_password", serde_json::json!(!cur));
            self.status = format!("Require password to wake {}", if !cur { "on" } else { "off" });
        } else if action == "dock:show_recents" {
            // Unreachable since v0.0.214 (the generic
            // dock: arm above now uses dock_default);
            // kept explicit so the default stays visible.
            let now = self.cfg_bool_toggle("dock.toml", "show_recents",
                dock_default("show_recents"));
            self.status = format!("Show recent apps in Dock {}", if now { "on" } else { "off" });
        } else if let Some(val) = action.strip_prefix("dockminfx:set:") {
            // v0.0.212 modal Apply: same dock.toml
            // minimise_effect write the cycler made.
            if ["scale", "slide", "genie"].contains(&val) {
                self.cfg_set("dock.toml", "minimise_effect", serde_json::json!(val));
                self.status = format!("Minimise effect: {} (markhor-wm reads it live)", val);
                println!("SETTINGS_MINFX {}", val);
            }
        } else if action == "dockminfx" {
            let cur = markhor_core::read_toml_json(&markhor_core::config_file("dock.toml"))
                .get("minimise_effect")
                .and_then(|v| v.as_str())
                .unwrap_or("scale")
                .to_string();
            let next = match cur.as_str() {
                "scale" => "slide",
                "slide" => "genie",
                _ => "scale",
            };
            self.cfg_set("dock.toml", "minimise_effect", serde_json::json!(next));
            self.status = format!("Minimise effect: {} (markhor-wm reads it live)", next);
        } else if action.starts_with("dockhide:") {
            let cur = markhor_core::read_toml_json(&markhor_core::config_file("dock.toml"))
                .get("autohide_delay_ms")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let next = (cur + if action.ends_with('+') { 250 } else { -250 }).clamp(0, 2000);
            self.cfg_set("dock.toml", "autohide_delay_ms", serde_json::json!(next));
            self.status = format!("Auto-hide delay: {:.2} s", next as f64 / 1000.0);
        } else if let Some(rest) = action.strip_prefix("corner-set:") {
            // v0.0.212 modal Apply: same corners.toml
            // write the cycler made, for the picked
            // action.
            if let Some((which, val)) = rest.split_once(':') {
                const ACTIONS: [&str; 6] = ["none", "mission-control", "launchpad", "notification-center", "lock-screen", "show-desktop"];
                let key = match which {
                    "tl" => "top_left",
                    "tr" => "top_right",
                    "bl" => "bottom_left",
                    _ => "bottom_right",
                };
                if ACTIONS.contains(&val) {
                    self.cfg_set("corners.toml", key, serde_json::json!(val));
                    self.status = format!("Hot corner {}: {} (markhor-wm reads it live)", key.replace('_', " "), val);
                    println!("SETTINGS_CORNER {} {}", key, val);
                }
            }
        } else if let Some(which) = action.strip_prefix("corner:") {
            const ACTIONS: [&str; 6] = ["none", "mission-control", "launchpad", "notification-center", "lock-screen", "show-desktop"];
            let key = match which {
                "tl" => "top_left",
                "tr" => "top_right",
                "bl" => "bottom_left",
                _ => "bottom_right",
            };
            let cur = markhor_core::read_toml_json(&markhor_core::config_file("corners.toml"))
                .get(key)
                .and_then(|v| v.as_str())
                .unwrap_or("none")
                .to_string();
            let idx = ACTIONS.iter().position(|a| *a == cur).unwrap_or(0);
            let next = ACTIONS[(idx + 1) % ACTIONS.len()];
            self.cfg_set("corners.toml", key, serde_json::json!(next));
            self.status = format!("Hot corner {}: {} (markhor-wm reads it live)", key.replace('_', " "), next);
        } else if action == "notif-dnd" {
            let now = self.cfg_bool_toggle("notify.toml", "dnd", false);
            self.status = format!("Do Not Disturb {}", if now { "on" } else { "off" });
        } else if action == "focus-schedule" {
            let now = self.cfg_bool_toggle(
                "notify.toml", "focus_schedule_enabled", false);
            self.status = format!("Focus schedule {} (markhor-notify reads \
                notify.toml live)", if now { "on" } else { "off" });
        } else if action.starts_with("focus-start:")
            || action.starts_with("focus-end:")
        {
            let (key, dflt) = if action.starts_with("focus-start:") {
                ("focus_start_minutes", 22 * 60)
            } else { ("focus_end_minutes", 7 * 60) };
            let cur = markhor_core::read_toml_json(
                &markhor_core::config_file("notify.toml"))
                .get(key).and_then(|v| v.as_i64()).unwrap_or(dflt);
            let next = (cur + if action.ends_with('+') { 30 } else { -30 })
                .rem_euclid(1440);
            self.cfg_set("notify.toml", key, serde_json::json!(next));
            self.status = format!("Focus schedule {} {:02}:{:02}",
                if key == "focus_start_minutes" { "starts" }
                else { "ends" }, next / 60, next % 60);
        } else if let Some(app) = action.strip_prefix("notif-app:") {
            let path = markhor_core::config_file("notify.toml");
            let mut nv = markhor_core::read_toml_json(&path);
            let mut disabled: Vec<String> = nv
                .get("disabled_apps")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                .unwrap_or_default();
            if disabled.iter().any(|d| d == app) {
                disabled.retain(|d| d != app);
                self.status = format!("Notifications from {} on", app);
            } else {
                disabled.push(app.to_string());
                self.status = format!("Notifications from {} off (markhor-notify drops them)", app);
            }
            let now_on = !disabled.iter().any(|d| d == app);
            if let Some(obj) = nv.as_object_mut() {
                obj.insert("disabled_apps".into(), serde_json::json!(disabled));
            }
            let _ = markhor_core::write_toml_json(&path, &nv);
            println!("SETTINGS_NOTIF_APP app={} on={}", app, now_on);
        } else if action == "clip-history" {
            let now = self.cfg_bool_toggle("clipboard.toml", "history_enabled", true);
            self.status = format!("Clipboard history recording {}", if now { "on" } else { "off" });
            println!("SETTINGS_CLIPBOARD_HISTORY {}", now);
        } else if action == "clip-pause" {
            let now = self.cfg_bool_toggle("clipboard.toml", "history_paused", false);
            self.status = format!("Clipboard history {}", if now { "paused" } else { "resumed" });
            println!("SETTINGS_CLIPBOARD_PAUSED {}", now);
        } else if action == "clip-clear" {
            let mut history = markhor_core::clipboard::History::load();
            let n = history.entries.len();
            history.clear();
            self.status = match history.save() {
                Ok(()) => format!("Clipboard history cleared ({} entries)", n),
                Err(e) => format!("Could not clear clipboard history: {}", e),
            };
            println!("SETTINGS_CLIPBOARD_CLEARED {}", n);
        } else if let Some(key) = action.strip_prefix("spot:") {
            let real_key = if key == "calc" { "calculator" } else { key };
            let now = self.cfg_bool_toggle("search.toml", real_key, true);
            self.status = format!("Moonlight {} {}", real_key, if now { "on" } else { "off" });
        } else if let Some(name) = action.strip_prefix("alert-sound:") {
            // v0.0.231: alert sound token (markhor-notify
            // plays it on banner when bell is on).
            if name.contains('/') {
                self.status = "Invalid alert sound".into();
            } else {
                self.cfg_set("sound.toml", "alert_sound",
                    serde_json::json!(name));
                self.status = if name.is_empty() {
                    "Alert sound: system default".into()
                } else {
                    format!("Alert sound: {}",
                        markhor_core::names::prettify_name(
                            name.trim_end_matches(".oga")
                                .trim_end_matches(".ogg")
                                .trim_end_matches(".wav")))
                };
                println!("SETTINGS_ALERT_SOUND {}", name);
            }
        } else if action == "ui-sounds" {
            let now = self.cfg_bool_toggle("sound.toml", "ui_sounds", false);
            self.status = format!("User interface sounds {}", if now { "on" } else { "off" });
            if now { markhor_core::play_ui_sound("pop"); }
        } else if action == "startup-chime" {
            let now = self.cfg_bool_toggle("sound.toml", "startup_chime", false);
            self.status = format!("Startup chime {}", if now { "on" } else { "off" });
        } else if action == "host:chime-play" {
            // Preview regardless of the toggle: temporarily
            // honour the file if present via direct player.
            if let Some(path) = markhor_core::ui_sound_path("startup") {
                for player in ["paplay", "pw-play", "aplay"] {
                    if markhor_core::which(player) {
                        let _ = std::process::Command::new(player).arg(&path).spawn();
                        break;
                    }
                }
                self.status = "Playing startup chime".into();
            } else {
                self.status = "Startup chime sound not installed".into();
            }
        } else if action == "bell" {
            let now = self.cfg_bool_toggle("sound.toml", "bell", true);
            let _ = std::process::Command::new("xset")
                .args(["b", if now { "on" } else { "off" }])
                .status();
            self.status = format!("Audible bell {} (xset applied; markhor-session re-applies at login)", if now { "on" } else { "off" });
        } else if action.starts_with("delay:") || action.starts_with("rate:") {
            let path = markhor_core::config_file("keyboard.toml");
            let mut kv = markhor_core::read_toml_json(&path);
            let (key, delta) = if action.starts_with("delay:") {
                ("repeat_delay", if action.ends_with('+') { 50 } else { -50 })
            } else {
                ("repeat_rate", if action.ends_with('+') { 2 } else { -2 })
            };
            let cur = kv.get(key).and_then(|v| v.as_i64()).unwrap_or(if key == "repeat_delay" { 500 } else { 30 });
            let next = (cur + delta).clamp(100, 2000);
            if let Some(obj) = kv.as_object_mut() {
                obj.insert(key.to_string(), serde_json::json!(next));
            }
            let _ = markhor_core::write_toml_json(&path, &kv);
            let delay = kv.get("repeat_delay").and_then(|v| v.as_i64()).unwrap_or(500);
            let rate = kv.get("repeat_rate").and_then(|v| v.as_i64()).unwrap_or(30);
            let _ = std::process::Command::new("xset")
                .args(["r", "rate", &delay.to_string(), &rate.to_string()])
                .status();
            self.status = format!("Keyboard repeat: delay {} ms, rate {}/s (applied via xset)", delay, rate);
        } else if let Some(act) = action.strip_prefix("keybind:") {
            // Item N8: arm capture — markhor-wm drops its global
            // grabs while _MARKHOR_KB_CAPTURE is set, so the next
            // combination pressed reaches this window.
            self.capture = Some(act.to_string());
            self.set_capture_prop(true);
            let label = markhor_core::keybinds::ACTIONS.iter().find(|a| a.0 == act).map(|a| a.1).unwrap_or(act);
            self.status = format!("Press the new shortcut for {} — Esc cancels", label);
            println!("KEYBIND_CAPTURE_START action={}", act);
        } else if action == "keybind-reset" {
            match markhor_core::keybinds::reset_all() {
                Ok(()) => {
                    self.status = "Shortcuts restored to defaults (markhor-wm re-grabs live)".to_string();
                    println!("KEYBIND_RESET");
                }
                Err(e) => self.status = format!("Could not restore defaults: {}", e),
            }
        }
        self.theme.poll();
        self.draw();
    }

    /// Item N8: publish/withdraw the capture flag markhor-wm watches.
    /// The value is the capture start time (unix seconds) so a
    /// crashed Settings cannot mute shortcuts forever — markhor-wm
    /// treats a flag older than 120 s as stale.
    fn set_capture_prop(&self, on: bool) {
        use x11rb::connection::Connection as _;
        use x11rb::protocol::xproto::ConnectionExt as _;
        let atom = self
            .conn
            .intern_atom(false, b"_MARKHOR_KB_CAPTURE")
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.atom);
        let Some(atom) = atom else { return };
        let root = self.conn.setup().roots[0].root;
        let val: u32 = if on {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as u32)
                .unwrap_or(1)
        } else {
            0
        };
        markhor_x11::set_cardinal(&self.conn, root, atom, &[val]);
        let _ = self.conn.flush();
    }

    /// Item N8: resolve one key press while a rebind capture is
    /// armed. Modifier-only presses are ignored (the user is
    /// still composing the chord); Escape cancels; anything
    /// else must carry Ctrl/Alt/Super or be a function key, so
    /// a plain letter can never become a typing-stealing grab.
    fn handle_capture_key(&mut self, keycode: u8, state: u16) {
        use x11rb::connection::Connection as _;
        use x11rb::protocol::xproto::ConnectionExt as _;
        let Some(action) = self.capture.clone() else { return };
        let setup = self.conn.setup().clone();
        let keysym = self
            .conn
            .get_keyboard_mapping(setup.min_keycode, setup.max_keycode - setup.min_keycode + 1)
            .ok()
            .and_then(|c| c.reply().ok())
            .and_then(|rep| {
                let per = rep.keysyms_per_keycode as usize;
                let idx = (keycode as usize).saturating_sub(setup.min_keycode as usize);
                rep.keysyms.get(idx * per).map(|k| *k as u32)
            })
            .unwrap_or(0);
        if (0xffe1..=0xffee).contains(&keysym) || keysym == 0xfe03 {
            return; // still composing the chord
        }
        self.capture = None;
        self.set_capture_prop(false);
        if keysym == 0xff1b {
            self.status = "Rebind cancelled".to_string();
            println!("KEYBIND_CAPTURE_CANCEL action={}", action);
            self.draw();
            return;
        }
        let mods = state & markhor_core::keybinds::MOD_RELEVANT;
        let is_fn = (0xffbe..=0xffc9).contains(&keysym);
        if mods & (markhor_core::keybinds::MOD_CTRL | markhor_core::keybinds::MOD_ALT | markhor_core::keybinds::MOD_SUPER) == 0 && !is_fn {
            self.status = "Shortcut needs Ctrl, Alt or Super (or a function key)".to_string();
            println!("KEYBIND_CAPTURE_REJECT action={} keysym={:#x}", action, keysym);
            self.draw();
            return;
        }
        match markhor_core::keybinds::format_binding(mods, keysym) {
            Some(text) if keybind_conflict(&action, &text).is_some() => {
                let other = keybind_conflict(&action, &text).unwrap();
                let name = |a: &str| markhor_core::keybinds::ACTIONS
                    .iter().find(|x| x.0 == a).map(|x| x.1)
                    .unwrap_or(a).to_string();
                self.confirm_action = Some(format!(
                    "keybind-swap:{}:{}:{}", action, other, text));
                self.confirm_label = format!(
                    "{} is already used by {}. Swap the two \
                     shortcuts ({} gets {}, {} gets your old one)",
                    text, name(&other), name(&action), text,
                    name(&other));
                self.status = format!(
                    "{} is already used by {} — confirm to swap, \
                     or Cancel to keep both", text, name(&other));
                println!("KEYBIND_CONFLICT action={} other={} binding={}",
                    action, other, text);
            }
            Some(text) => match markhor_core::keybinds::set(&action, &text) {
                Ok(()) => {
                    self.status = format!("{} is now {} (markhor-wm re-grabs live)", action, text);
                    println!("KEYBIND_SET action={} binding={}", action, text);
                    markhor_core::log("markhor-settings", &format!("KEYBIND_SET action={} binding={}", action, text));
                }
                Err(e) => self.status = format!("Could not save shortcut: {}", e),
            },
            None => self.status = "That key cannot be used as a shortcut".to_string(),
        }
        self.draw();
    }
}

/// First connected RANDR output: (name, modes in listed order,
/// current mode). Parsed from `xrandr --query` — the same source
/// the shell itself must honour, so the Displays page always tells
/// the truth about the live server (incl. xorgxrdp resizes).
/// Parse `xrandr --query`: first connected output,
/// its modes with refresh rates, current mode + rate.
/// Pure.
fn parse_xrandr(text: &str)
    -> (String, Vec<(String, Option<f64>)>, String, Option<f64>)
{
    let mut name = String::new();
    let mut modes: Vec<(String, Option<f64>)> = Vec::new();
    let mut current = String::new();
    let mut current_hz: Option<f64> = None;
    let mut in_output = false;
    for line in text.lines() {
        if line.contains(" connected") {
            if name.is_empty() {
                name = line.split_whitespace().next()
                    .unwrap_or("").to_string();
                in_output = true;
            } else {
                in_output = false;
            }
            continue;
        }
        if in_output {
            if line.starts_with(|c: char| c.is_whitespace()) {
                let mut toks = line.split_whitespace();
                if let Some(tok) = toks.next() {
                    let is_mode = tok.split('x').count() == 2
                        && tok.chars().all(|c| c.is_ascii_digit() || c == 'x');
                    if is_mode {
                        // Rates follow: "60.00*+  59.94"
                        let mut best: Option<f64> = None;
                        for r in toks {
                            let star = r.contains('*');
                            let v: Option<f64> = r
                                .trim_end_matches(['*', '+'])
                                .parse().ok();
                            if star {
                                current = tok.to_string();
                                current_hz = v;
                            }
                            if let Some(v) = v {
                                best = Some(best.map(|b: f64| b.max(v))
                                    .unwrap_or(v));
                            }
                        }
                        if !modes.iter().any(|(m, _)| m == tok) {
                            modes.push((tok.to_string(), best));
                        }
                    }
                }
            } else {
                in_output = false;
            }
        }
    }
    (name, modes, current, current_hz)
}

fn xrandr_first_output() -> (String, Vec<String>, String) {
    let (name, modes, current, _) = xrandr_first_output_hz();
    (name, modes.into_iter().map(|(m, _)| m).collect(), current)
}

fn xrandr_first_output_hz()
    -> (String, Vec<(String, Option<f64>)>, String, Option<f64>)
{
    let Ok(out) = std::process::Command::new("xrandr")
        .arg("--query").output() else {
        return (String::new(), Vec::new(), String::new(), None);
    };
    parse_xrandr(&String::from_utf8_lossy(&out.stdout))
}

/// EDID monitor-name descriptor (tag 0xFC) from raw
/// EDID bytes. Pure.
fn parse_edid_name(edid: &[u8]) -> Option<String> {
    if edid.len() < 128 {
        return None;
    }
    for block in 0..4 {
        let off = 54 + block * 18;
        if off + 18 > edid.len() {
            break;
        }
        let d = &edid[off..off + 18];
        if d[0] == 0 && d[1] == 0 && d[2] == 0 && d[3] == 0xFC {
            let name: String = d[5..]
                .iter()
                .take_while(|b| **b != 0x0A && **b != 0)
                .map(|b| *b as char)
                .collect();
            let name = name.trim().to_string();
            // v0.0.249 (.67 VM): unknown PCI ids parse to
            // a bare "Device" - omit the row, never show it.
            if !name.is_empty() && name != "Device"
                && !name.starts_with("Device ") {
                return Some(name);
            }
            return None;
        }
    }
    None
}

/// Friendly display name: EDID monitor name from
/// /sys/class/drm, else connector friendly-ised.
/// Cached per connector (painters call per band).
fn display_friendly(output: &str) -> String {
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, String>>> =
        std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(|| std::sync::Mutex::new(
        std::collections::HashMap::new()));
    if let Ok(map) = cache.lock() {
        if let Some(v) = map.get(output) {
            return v.clone();
        }
    }
    let mut found: Option<String> = None;
    if let Ok(rd) = std::fs::read_dir("/sys/class/drm") {
        for e in rd.flatten() {
            let dir_name = e.file_name().to_string_lossy().to_string();
            // card0-HDMI-A-1 vs xrandr HDMI-1: suffix match
            // on the connector tail.
            let tail = output.rsplit('-').next().unwrap_or(output);
            let kind = output.trim_end_matches(tail).trim_end_matches('-');
            if dir_name.contains(kind) && dir_name.ends_with(tail) {
                if let Ok(edid) = std::fs::read(e.path().join("edid")) {
                    if let Some(n) = parse_edid_name(&edid) {
                        found = Some(n);
                        break;
                    }
                }
            }
        }
    }
    let out = found.unwrap_or_else(|| {
        let n = markhor_core::names::connector_friendly(output);
        if n.eq_ignore_ascii_case("screen") || n.is_empty() {
            "Display".into()
        } else { n }
    });
    if let Ok(mut map) = cache.lock() {
        map.insert(output.to_string(), out.clone());
    }
    out
}

/// S14-120: xrandr --scale sizes the FRAMEBUFFER, so
/// 1.5x1.5 makes the UI smaller. display.toml's `scale`
/// token is that xrandr value (markhor-session replays
/// it verbatim at login, so the token must stay xrandr
/// truth); the UI percent is its reciprocal. 150% UI =
/// --scale 0.6667, 75% = 1.3333, 100% = 1 (always sent,
/// so returning to 100% really clears an old scale).
fn ui_scale_to_xrandr(ui: f64) -> f64 {
    if ui <= 0.0 { 1.0 } else { 1.0 / ui }
}
fn xrandr_scale_to_ui(token: f64) -> f64 {
    if token <= 0.0 { 1.0 } else { 1.0 / token }
}
fn xrandr_scale_arg(token: f64) -> String {
    format!("{:.4}x{:.4}", token, token)
}

/// Apply display tokens right now (the same xrandr invocation
/// markhor-session repeats at login). `scale` is the
/// xrandr token; status is returned, never swallowed.
fn xrandr_apply(mode: &str, scale: f64) -> Result<String, String> {
    let (output, _, _) = xrandr_first_output();
    if output.is_empty() {
        return Err("no connected display reported by xrandr".into());
    }
    let mut args: Vec<String> = vec!["--output".into(), output];
    if !mode.is_empty() {
        args.push("--mode".into());
        args.push(mode.to_string());
    }
    args.push("--scale".into());
    args.push(xrandr_scale_arg(scale));
    run_cmd("xrandr",
        &args.iter().map(|s| s.as_str()).collect::<Vec<_>>())
}

/// Idle-time presets (minutes) offered by the Lock Screen steppers:
/// Never, 1, 5, 10, 15, 30, 60. Values between presets (a hand-edited
/// lock.toml) step to the next preset in the chosen direction.
fn step_idle_preset(cur: f64, up: bool) -> f64 {
    const PRESETS: [f64; 7] = [0.0, 1.0, 5.0, 10.0, 15.0, 30.0, 60.0];
    if up {
        PRESETS.iter().copied().find(|p| *p > cur + 0.001).unwrap_or(60.0)
    } else {
        PRESETS.iter().rev().copied().find(|p| *p < cur - 0.001).unwrap_or(0.0)
    }
}

/// v0.0.130 About-app dialog name/version bound.
/// Audit: both lines painted unbounded via draw_text
/// at x=116 in the 480-wide dialog, while the comment
/// between them was already boxed to w-140. The name
/// comes from the .desktop entry (a user entry can be
/// arbitrarily long) and the version line is the
/// owning package + dpkg version verbatim, so either
/// could run past the dialog edge, especially at
/// larger customised text sizes. Now both ellipsise
/// into the width left after the spacing_xl right
/// margin — the same content width as the comment —
/// ink at the same origins, so a line that fits
/// paints exactly as before.
fn about_app_line_max_w(w: i32, spacing_xl: i32) -> f64 {
    (w as f64 - 116.0 - spacing_xl as f64).max(0.0)
}

/// v0.0.162: About-app dialog layout (the comment
/// kept a 3-line cap in the fixed 480x320 dialog,
/// silently truncating long .desktop comments).
/// The dialog now grows for the full measured
/// comment — version/footer/licence/Close shift
/// below it — bounded by the screen: width caps
/// at the screen less spacing_lg margins (the
/// comment rewraps narrower), height caps the
/// same way and only then does the comment
/// viewport scroll (wheel, gutter thumb) instead
/// of truncating. A comment that fit the old
/// dialog keeps the exact old geometry (version
/// 132, footer 176, licence 200, h 320). Pure.
struct AboutLayout {
    w: i32,
    h: i32,
    comment_view_h: i32,
    comment_scroll_max: i32,
    version_y: i32,
    footer_y: i32,
    licence_y: i32,
}

fn about_app_width(footer_need: i32, spacing_xl: i32, spacing_lg: i32,
                   screen_w: i32) -> i32 {
    let want = 480.max(24 + footer_need + spacing_xl);
    want.min((screen_w - 2 * spacing_lg).max(280.min(want)))
}

fn about_app_layout(w: i32, comment_h: i32, spacing_sm: i32,
                    h_cap: i32) -> AboutLayout {
    // Comment top 68; the old dialog reserved down
    // to version 132 (64) whatever the comment.
    let reserved = 64.max(comment_h + spacing_sm);
    let version_y = 68 + reserved;
    let footer_y = version_y + 44;
    let licence_y = footer_y + 24;
    let h_want = 320.max(licence_y + 120);
    let h = h_want.min(h_cap.max(200));
    if h >= h_want {
        AboutLayout { w, h, comment_view_h: comment_h.max(0),
                      comment_scroll_max: 0,
                      version_y, footer_y, licence_y }
    } else {
        // Capped: version/footer/licence/Close pin
        // to the capped height, comment scrolls in
        // the viewport left above them.
        let licence_y = h - 120;
        let footer_y = licence_y - 24;
        let version_y = footer_y - 44;
        let view_h = (version_y - spacing_sm - 68).max(0);
        AboutLayout { w, h, comment_view_h: view_h,
                      comment_scroll_max: (comment_h - view_h).max(0),
                      version_y, footer_y, licence_y }
    }
}

/// v0.0.163: About-dialog comment keyboard scroll
/// (v0.0.162 was wheel-only, and any key dismissed
/// the dialog). Down/Up move one measured line,
/// Page_Down/Page_Up one viewport page, Home/End
/// jump to the ends; clamped to the scroll range.
/// Returns None for non-scroll keys (the caller
/// dismisses on Escape/Return only). Pure.
fn about_key_scroll(keysym: u32, current: i32, max: i32,
                    line: i32, page: i32) -> Option<i32> {
    let next = match keysym {
        0xff54 => current + line.max(1),          // Down
        0xff52 => current - line.max(1),          // Up
        0xff56 => current + page.max(1),          // Page_Down
        0xff55 => current - page.max(1),          // Page_Up
        0xff50 => 0,                              // Home
        0xff57 => max,                            // End
        _ => return None,
    };
    Some(next.clamp(0, max.max(0)))
}

/// Item N5: the panel's About <App> dialog — a small real
/// window built from the app's .desktop data (name, comment,
/// branded icon, owning-package version), not a hardcoded
/// string. Any click on Close (or Esc) dismisses it.
fn run_about_app(id: &str) {
    let apps = markhor_core::apps::scan();
    let entry = apps.iter().find(|a| a.id == id);
    let (name, comment, icon, categories) = match entry {
        Some(a) => (a.name.clone(), a.comment.clone(), a.icon.clone(), a.categories.clone()),
        None => (markhor_core::apps::prettify_class(id), String::new(), id.to_string(), String::new()),
    };
    // Owning-package version: markhor-* apps ship in the markhor
    // .deb (so their version IS the Markhor version); anything
    // else is resolved through dpkg, verbatim.
    let version = if id.starts_with("markhor-") {
        format!("Markhor {}", markhor_core::version())
    } else {
        let desk = format!("/usr/share/applications/{}.desktop", id);
        let pkg = std::process::Command::new("dpkg-query")
            .args(["-S", &desk])
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .and_then(|s| s.split(':').next().map(|p| p.trim().to_string()))
            .filter(|p| !p.is_empty());
        match pkg {
            Some(p) => {
                let v = std::process::Command::new("dpkg-query")
                    .args(["-W", "-f=${Version}", &p])
                    .output()
                    .ok()
                    .and_then(|o| String::from_utf8(o.stdout).ok())
                    .unwrap_or_default();
                if v.is_empty() { p } else { format!("{} {}", p, v) }
            }
            None => "version unknown".to_string(),
        }
    };
    let (conn, screen) = match markhor_x11::connect() {
        Ok(v) => v,
        Err(e) => {
            markhor_core::log("markhor-settings", &format!("about-app connect failed: {}", e));
            std::process::exit(1);
        }
    };
    let root = markhor_x11::root(&conn, screen);
    let theme = LiveTheme::new();
    let m = theme.metrics.clone();
    let t = theme.theme.clone();
    // v0.0.160: the dialog widens for the measured
    // footer line (440 at font_size 17, bound 432 in
    // the 480 dialog) instead of ellipsising it;
    // 480 at the default text size.
    let footer_need = cairo::ImageSurface::create(cairo::Format::ARgb32, 1, 1)
        .ok()
        .and_then(|surf| cairo::Context::new(&surf).ok())
        .map(|ctx| markhor_render::text_size(&ctx, &m.font_family, m.font_size,
            markhor_render::Weight::Normal,
            "Part of the Markhor desktop environment.").0.ceil() as i32)
        .unwrap_or(0);
    // v0.0.162: dialog grows for the full comment,
    // bounded by the screen (about_app_layout);
    // position clamps inside the screen margins.
    let (screen_w, screen_h) = markhor_x11::screen_size(&conn, screen);
    let (screen_w, screen_h) = (screen_w as i32, screen_h as i32);
    let w = about_app_width(footer_need, m.spacing_xl, m.spacing_lg, screen_w);
    let (comment_h, comment_lines) = cairo::ImageSurface::create(cairo::Format::ARgb32, 1, 1)
        .ok()
        .and_then(|surf| cairo::Context::new(&surf).ok())
        .map(|ctx| {
            let (hh, ll, _) = markhor_render::wrapped_text_height(&ctx,
                (w - 140).max(0) as f64, &m.font_family, m.font_size,
                markhor_render::Weight::Normal, &comment, 0);
            (hh.ceil() as i32, ll)
        })
        .unwrap_or((0, 0));
    let comment_h = if comment.is_empty() { 0 } else { comment_h };
    // Height cap reserves the frame titlebar, a
    // spacing_lg top margin and the Dock's strip
    // (icon + padding + bottom margin tokens) so
    // Close never lands behind the Dock.
    let h_cap = screen_h - m.titlebar_height - m.spacing_lg
        - (m.dock_icon_size + 2 * m.dock_padding + m.dock_bottom_margin);
    let lay = about_app_layout(w, comment_h, m.spacing_sm, h_cap);
    let (w, h) = (lay.w, lay.h);
    let win_x = 200.min((screen_w - w - m.spacing_lg).max(m.spacing_lg));
    let dock_reserve = m.dock_icon_size + 2 * m.dock_padding
        + m.dock_bottom_margin;
    let win_y = 120.min((screen_h - m.titlebar_height - dock_reserve - h)
        .max(m.spacing_lg));
    let comment_scroll = std::cell::Cell::new(0i32);
    let win = markhor_x11::create_window_bg(
        &conn,
        root,
        win_x as i16,
        win_y as i16,
        w as u16,
        h as u16,
        EventMask::EXPOSURE | EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE
            | EventMask::POINTER_MOTION | EventMask::KEY_PRESS | EventMask::STRUCTURE_NOTIFY,
        false,
        Some(t.colors.surface_pixel()),
    )
    .expect("about window");
    markhor_x11::set_str_property(&conn, win, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), &format!("About {}", name));
    {
        let atoms = markhor_x11::Atoms::load(&conn).expect("atoms");
        markhor_x11::set_str_property(&conn, win, atoms.net_wm_name, atoms.utf8_string, &format!("About {}", name));
    }
    let wm_class: &[u8] = b"markhor-settings\0Settings\0";
    let _ = conn.change_property(PropMode::REPLACE, win, AtomEnum::WM_CLASS, AtomEnum::STRING, 8, wm_class.len() as u32, wm_class);
    // Measured fixed dialog: neither crushable nor an
    // empty slab when maximised.
    markhor_appkit::set_size_hints(&conn, win,
        markhor_appkit::WindowSize::capped(w, h, w, h));
    markhor_appkit::advertise_wm_delete(&conn, win);
    let _ = conn.map_window(win);
    conn.flush().unwrap();
    let mut icons = markhor_render::IconCache::new(&t.icon_theme);
    // v0.0.130 last logged name/version geometries.
    let lines_log = std::cell::RefCell::new(Vec::<String>::new());
    let draw = |conn: &Conn, win: Window, icons: &mut markhor_render::IconCache| {
        let mut surface = markhor_render::new_surface(w, h);
        {
            let ctx = cairo::Context::new(&surface).unwrap();
            markhor_render::set(&ctx, t.colors.c(&t.colors.background));
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
            icons.draw_icon_app(&ctx, &icon, &name, &categories, 24.0, 24.0, 72.0);
            // v0.0.130: boxed name + version lines (were
            // unbounded draw_text; a long .desktop name
            // or package/version ran past the edge).
            let (name_w, _) = markhor_render::text_size(&ctx, &m.font_family, m.title_font_size, markhor_render::Weight::Bold, &name);
            let (version_w, _) = markhor_render::text_size(&ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, &version);
            let line_max = about_app_line_max_w(w, m.spacing_xl);
            let (footer_w, _) = markhor_render::text_size(&ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, "Part of the Markhor desktop environment.");
            let footer_max = (w - 24 - m.spacing_xl).max(0) as f64;
            // v0.0.163: painted thumb geometry, logged
            // so the proof drags the real thumb rect.
            let (thumb_y, thumb_h) = if lay.comment_scroll_max > 0 {
                markhor_appkit::scrollbar_thumb(
                    68, lay.comment_view_h, lay.comment_view_h,
                    lay.comment_scroll_max, comment_scroll.get())
            } else { (68, 0) };
            let log = format!("name_w={} version_w={} max_w={} x=116 w={} h={} name_chars={} version_chars={} footer_w={} footer_max={} comment_chars={} comment_lines={} comment_h={} comment_view_h={} comment_scroll_max={} comment_scroll={} version_y={} footer_y={} licence_y={} screen_w={} screen_h={} h_cap={} win_y={} thumb_x={} thumb_y={} thumb_h={}",
                name_w.round() as i32, version_w.round() as i32,
                line_max.round() as i32, w, h,
                name.chars().count(), version.chars().count(),
                footer_w.round() as i32, footer_max.round() as i32,
                comment.chars().count(), comment_lines, comment_h,
                lay.comment_view_h, lay.comment_scroll_max,
                comment_scroll.get(), lay.version_y, lay.footer_y,
                lay.licence_y, screen_w, screen_h, h_cap, win_y,
                w - m.spacing_lg - 2, thumb_y, thumb_h);
            if !lines_log.borrow().contains(&log) {
                println!("ABOUT_APP_LINES {}", log);
                lines_log.borrow_mut().push(log);
            }
            markhor_render::draw_text_box(&ctx, 116.0, 34.0, line_max, &m.font_family, m.title_font_size, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), &name, false);
            if !comment.is_empty() {
                // v0.0.162: full comment, no line cap;
                // clipped to its viewport and wheel-
                // scrolled only when the screen-capped
                // dialog cannot grow enough.
                ctx.save().unwrap();
                ctx.rectangle(116.0, 68.0, (w - 140).max(0) as f64,
                              lay.comment_view_h.max(0) as f64);
                ctx.clip();
                markhor_render::draw_text_multiline(&ctx, 116.0,
                    (68 - comment_scroll.get()) as f64, (w - 140) as f64,
                    &m.font_family, m.font_size, markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary), &comment, 0, false);
                ctx.restore().unwrap();
                if lay.comment_scroll_max > 0 {
                    markhor_render::fill_rounded(&ctx, (w - m.spacing_lg - 2) as f64,
                        thumb_y as f64, 6.0, thumb_h as f64, m.radius_xs,
                        t.colors.c(&t.colors.text_secondary).with_alpha(0.7));
                }
            }
            markhor_render::draw_text_box(&ctx, 116.0, lay.version_y as f64, line_max, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &version, false);
            markhor_render::draw_text_box(&ctx, 24.0, lay.footer_y as f64, footer_max, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "Part of the Markhor desktop environment.", false);
            markhor_render::draw_text_box(&ctx, 24.0, lay.licence_y as f64, footer_max, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "Licence: GPL-3.0-or-later", false);
            // Close button.
            let (fill, ink) = t.colors.accent_pair();
            markhor_render::fill_rounded(&ctx, (w - 124) as f64, (h - 48) as f64, 100.0, 28.0, m.control_radius, fill);
            markhor_render::draw_text_box_vcenter(&ctx, (w - 124) as f64, (h - 48) as f64, 100.0, 28.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, ink, "Close", true);
        }
        markhor_render::present(conn, win, &mut surface, 0, 0);
    };
    draw(&conn, win, &mut icons);
    println!("ABOUT_APP_READY id={} name={}", id, name);
    markhor_core::log("markhor-settings", &format!("ABOUT_APP_READY id={}", id));
    // v0.0.163: thumb drag state (grab offset below
    // the thumb top, preserved so the thumb never
    // jumps on grab — shared scrollbar_drag_scroll).
    let mut thumb_drag: Option<i32> = None;
    loop {
        let event = match conn.poll_for_event() {
            Ok(Some(e)) => e,
            Ok(None) => {
                markhor_x11::wait_readable(&conn, 100);
                continue;
            }
            Err(_) => break,
        };
        if markhor_appkit::wm_delete_window_of(&conn, &event).is_some() {
            println!("WM_DELETE_CLOSE app=settings-about");
            break;
        }
        match event {
            Event::Expose(e) if e.count == 0 => draw(&conn, win, &mut icons),
            Event::ButtonPress(e) => {
                let (x, y) = (e.event_x as i32, e.event_y as i32);
                // v0.0.162: wheel scrolls the comment
                // viewport when the dialog is capped.
                if (e.detail == 4 || e.detail == 5)
                    && lay.comment_scroll_max > 0 {
                    let step = markhor_render::line_height(&m, m.font_size).ceil() as i32;
                    let next = (comment_scroll.get()
                        + if e.detail == 5 { step } else { -step })
                        .clamp(0, lay.comment_scroll_max);
                    if next != comment_scroll.get() {
                        comment_scroll.set(next);
                        println!("ABOUT_APP_SCROLL offset={} max={} via=wheel",
                                 next, lay.comment_scroll_max);
                        draw(&conn, win, &mut icons);
                    }
                } else if e.detail == 1 && lay.comment_scroll_max > 0
                    && x >= w - m.spacing_lg - 2 - m.spacing_xs
                    && x < w - m.spacing_lg - 2 + 6 + m.spacing_xs
                    && y >= 68 && y < 68 + lay.comment_view_h {
                    // v0.0.163: scrollbar gutter, same
                    // contract as the Settings pages —
                    // thumb press drags 1:1, track click
                    // pages/jumps per the scrollbar_click
                    // token. Hit strip is the painted
                    // 6 px thumb widened by spacing_xs.
                    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
                        68, lay.comment_view_h, lay.comment_view_h,
                        lay.comment_scroll_max, comment_scroll.get());
                    if y >= thumb_y && y < thumb_y + thumb_h {
                        thumb_drag = Some(y - thumb_y);
                        println!("ABOUT_APP_DRAG_BEGIN offset={} max={} grab={}",
                                 comment_scroll.get(),
                                 lay.comment_scroll_max, y - thumb_y);
                    } else {
                        let next = markhor_appkit::scrollbar_click_scroll(
                            y, 68, lay.comment_view_h,
                            comment_scroll.get(), lay.comment_scroll_max,
                            lay.comment_view_h,
                            m.scrollbar_click == "position");
                        if next != comment_scroll.get() {
                            comment_scroll.set(next);
                            println!("ABOUT_APP_SCROLL offset={} max={} via=track",
                                     next, lay.comment_scroll_max);
                            draw(&conn, win, &mut icons);
                        }
                    }
                } else if e.detail == 1 && x >= w - 124 && y >= h - 48 {
                    break;
                }
            }
            Event::MotionNotify(e) => {
                if let Some(grab) = thumb_drag {
                    let (_, thumb_h) = markhor_appkit::scrollbar_thumb(
                        68, lay.comment_view_h, lay.comment_view_h,
                        lay.comment_scroll_max, comment_scroll.get());
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, 68,
                        lay.comment_view_h, thumb_h,
                        lay.comment_scroll_max);
                    if next != comment_scroll.get() {
                        comment_scroll.set(next);
                        println!("ABOUT_APP_SCROLL offset={} max={} via=drag",
                                 next, lay.comment_scroll_max);
                        draw(&conn, win, &mut icons);
                    }
                }
            }
            Event::ButtonRelease(e) => {
                if e.detail == 1 && thumb_drag.take().is_some() {
                    println!("ABOUT_APP_DRAG_END offset={} max={}",
                             comment_scroll.get(), lay.comment_scroll_max);
                    draw(&conn, win, &mut icons);
                }
            }
            Event::KeyPress(e) => {
                // v0.0.163: scroll keys scroll (when
                // capped); Escape/Return dismiss; other
                // keys no longer dismiss by accident.
                let setup = conn.setup().clone();
                let keysym = conn
                    .get_keyboard_mapping(setup.min_keycode,
                        setup.max_keycode - setup.min_keycode + 1)
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .and_then(|rep| {
                        let per = rep.keysyms_per_keycode as usize;
                        let idx = (e.detail as usize)
                            .saturating_sub(setup.min_keycode as usize);
                        rep.keysyms.get(idx * per).map(|k| *k as u32)
                    })
                    .unwrap_or(0);
                if keysym == 0xff1b || keysym == 0xff0d {
                    break;
                }
                if lay.comment_scroll_max > 0 {
                    let line = markhor_render::line_height(&m, m.font_size)
                        .ceil() as i32;
                    if let Some(next) = about_key_scroll(
                        keysym, comment_scroll.get(),
                        lay.comment_scroll_max, line,
                        lay.comment_view_h) {
                        if next != comment_scroll.get() {
                            comment_scroll.set(next);
                            println!("ABOUT_APP_SCROLL offset={} max={} via=key keysym={:#x}",
                                     next, lay.comment_scroll_max, keysym);
                            draw(&conn, win, &mut icons);
                        }
                    }
                }
            }
            _ => {}
        }
        let _ = conn.flush();
    }
}

/// v0.0.158 Theme Editor colour tokens (theme.toml [colors]).
const TE_COLORS: &[(&str, &str)] = &[
    ("background", "Background"),
    ("surface", "Surface"),
    ("text", "Text"),
    ("text_secondary", "Secondary text"),
    ("accent", "Accent"),
    ("border", "Border"),
    ("selection", "Selection"),
    ("menu_background", "Menu background"),
    ("traffic_close", "Close button"),
    ("traffic_min", "Minimise button"),
    ("traffic_max", "Maximise button"),
    ("shadow", "Shadow"),
    ("wallpaper_fallback", "Wallpaper fallback"),
];

/// Palette swatches offered for the selected colour.
const TE_SWATCHES: &[&str] = &[
    "#0071e3", "#0a84ff", "#64d2ff", "#30d158", "#34c759", "#ffd60a",
    "#ff9500", "#ff6482", "#ff375f", "#bf5af2", "#5e5ce6", "#8e8e93",
    "#1d1d1f", "#3a3a3c", "#f5f5f7", "#ffffff", "#c96f1e", "#2dd4bf",
    "#e4572e", "#7fb069", "#f2a541", "#123036", "#fffaf0", "#000000",
];

/// Geometry sliders: (metrics key, label, min, max, step, is_float).
/// Ranges are sane clamps around the macOS-measured defaults;
/// the full token list lives in docs/CUSTOMISATION.md.
const TE_METRICS: &[(&str, &str, f64, f64, f64, bool)] = &[
    ("spacing_xs", "Spacing XS", 0.0, 16.0, 1.0, false),
    ("spacing_sm", "Spacing S", 0.0, 24.0, 1.0, false),
    ("spacing_md", "Spacing M", 0.0, 32.0, 1.0, false),
    ("spacing_lg", "Spacing L", 0.0, 40.0, 1.0, false),
    ("spacing_xl", "Spacing XL", 0.0, 48.0, 1.0, false),
    ("toolbar_padding", "Toolbar padding", 0.0, 40.0, 1.0, false),
    ("toolbar_gap", "Toolbar gap", 0.0, 32.0, 1.0, false),
    ("radius_sm", "Radius S", 0.0, 20.0, 1.0, true),
    ("radius_md", "Radius M", 0.0, 24.0, 1.0, true),
    ("radius_lg", "Radius L", 0.0, 32.0, 1.0, true),
    ("window_radius", "Window radius", 0.0, 28.0, 1.0, true),
    ("card_radius", "Card radius", 0.0, 28.0, 1.0, true),
    ("dock_radius", "Dock radius", 0.0, 36.0, 1.0, true),
    ("dense_row_height", "Dense row height", 16.0, 40.0, 1.0, false),
    ("list_row_height", "List row height", 20.0, 48.0, 1.0, false),
    ("sidebar_row_height", "Sidebar row height", 20.0, 52.0, 1.0, false),
    ("comfortable_row_height", "Comfortable row height", 24.0, 60.0, 1.0, false),
    ("two_line_row_height", "Two-line row height", 30.0, 72.0, 1.0, false),
    ("large_row_height", "Large row height", 36.0, 84.0, 1.0, false),
    ("card_row_height", "Card row height", 40.0, 96.0, 1.0, false),
    ("form_row_height", "Form row height", 32.0, 72.0, 1.0, false),
    ("card_padding", "Card padding", 0.0, 40.0, 1.0, false),
    ("section_gap", "Section gap", 0.0, 48.0, 1.0, false),
    ("content_edge_padding", "Content edge padding", 0.0, 48.0, 1.0, false),
    ("menu_padding_x", "Menu padding X", 0.0, 40.0, 1.0, false),
    ("menu_separator_height", "Menu separator height", 1.0, 24.0, 1.0, false),
    ("settings_page_top", "Settings page top", 32.0, 120.0, 1.0, false),
    ("settings_heading_gap", "Settings heading gap", 16.0, 96.0, 1.0, false),
    ("status_band_height", "Status band height", 24.0, 80.0, 1.0, false),
    ("cc_gap", "Control Hub gap", 0.0, 40.0, 1.0, false),
    ("row_padding_x", "Row padding X", 0.0, 24.0, 1.0, false),
    ("row_padding_y", "Row padding Y", 0.0, 16.0, 1.0, false),
    ("selection_padding_x", "Selection padding X", 0.0, 20.0, 1.0, false),
    ("paragraph_spacing", "Paragraph spacing", 0.0, 24.0, 1.0, false),
    ("font_size", "Text size (pt)", 10.0, 20.0, 1.0, true),
    ("title_font_size", "Title size (pt)", 12.0, 28.0, 1.0, true),
    ("heading_font_size", "Heading size (pt)", 10.0, 22.0, 1.0, true),
    ("panel_height", "Menu bar height", 20.0, 44.0, 1.0, false),
    ("settings_control_height", "Settings control height", 18.0, 40.0, 1.0, false),
    ("panel_padding", "Menu bar padding", 4.0, 32.0, 1.0, false),
    ("dock_icon_size", "Dock icon size", 24.0, 96.0, 2.0, false),
    ("dock_gap", "Dock icon gap", 0.0, 24.0, 1.0, false),
    ("dock_padding", "Dock padding", 0.0, 24.0, 1.0, false),
    ("dock_bottom_margin", "Dock bottom margin", 0.0, 32.0, 1.0, false),
    ("sidebar_width", "Sidebar width", 160.0, 360.0, 4.0, false),
    ("files_sidebar_width", "Files sidebar width", 120.0, 320.0, 4.0, false),
    ("notes_sidebar_width", "Notes sidebar width", 160.0, 420.0, 4.0, false),
    ("music_sidebar_width", "Music sidebar width", 140.0, 360.0, 4.0, false),
    ("control_panel_width", "Control Hub width", 300.0, 520.0, 4.0, false),
    ("spotlight_width", "Moonlight width", 440.0, 900.0, 10.0, false),
    ("banner_width", "Banner width", 260.0, 520.0, 10.0, false),
    ("auth_sheet_width", "Authentication sheet width", 320.0, 560.0, 4.0, false),
    ("auth_icon_size", "Authentication icon size", 32.0, 72.0, 2.0, false),
    ("translucency_alpha", "Frosted tint opacity", 0.3, 1.0, 0.01, true),
    ("shadow_alpha", "Shadow opacity", 0.0, 0.8, 0.01, true),
    ("shadow_radius", "Shadow radius", 0.0, 48.0, 2.0, false),
];

fn metric_group(key: &str) -> &'static str {
    match key {
        k if k.starts_with("spacing_") || k.starts_with("toolbar_")
            || k.starts_with("menu_padding") || k == "cc_gap"
            || k.starts_with("settings_") || k == "status_band_height"
            || k == "menu_separator_height" => "Spacing scale",
        k if k.contains("radius") => "Corner radii",
        k if k.contains("row") || k.contains("selection_padding") || k == "paragraph_spacing" => "Rows & lists",
        k if k.contains("font_size") => "Typography",
        k if k.starts_with("panel_") || k.starts_with("dock_") => "Menu bar & Dock",
        k if k.contains("sidebar") || k.contains("width") => "Panels & sidebars",
        _ => "Effects",
    }
}

fn fmt_metric_value(v: f64, is_float: bool) -> String {
    if is_float {
        if (v - v.round()).abs() < 0.005 {
            format!("{}", v.round() as i64)
        } else {
            format!("{:.2}", v)
        }
    } else {
        format!("{}", v.round() as i64)
    }
}

/// Normalise a user-typed colour to #rrggbb (accepts an
/// optional leading # and the 3-digit shorthand). None =
/// invalid; callers must not write anything then.
fn parse_hex_color(s: &str) -> Option<String> {
    let h = s.trim().trim_start_matches('#');
    let expand = |c: u8| -> Option<String> {
        let ch = c as char;
        if ch.is_ascii_hexdigit() {
            Some(format!("{0}{0}", ch.to_ascii_lowercase()))
        } else {
            None
        }
    };
    match h.len() {
        3 => {
            let b = h.as_bytes();
            Some(format!("#{}{}{}", expand(b[0])?, expand(b[1])?, expand(b[2])?))
        }
        6 if h.chars().all(|c| c.is_ascii_hexdigit()) => {
            Some(format!("#{}", h.to_ascii_lowercase()))
        }
        _ => None,
    }
}

fn hex_channels(hex: &str) -> (u8, u8, u8) {
    let h = hex.trim_start_matches('#');
    let p = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or("0"), 16).unwrap_or(0);
    (p(0), p(2), p(4))
}

fn theme_color(t: &Theme, key: &str) -> Option<String> {
    let c = &t.colors;
    Some(match key {
        "background" => c.background.clone(),
        "surface" => c.surface.clone(),
        "text" => c.text.clone(),
        "text_secondary" => c.text_secondary.clone(),
        "accent" => c.accent.clone(),
        "border" => c.border.clone(),
        "selection" => c.selection.clone(),
        "menu_background" => c.menu_background.clone(),
        "traffic_close" => c.traffic_close.clone(),
        "traffic_min" => c.traffic_min.clone(),
        "traffic_max" => c.traffic_max.clone(),
        "shadow" => c.shadow.clone(),
        "wallpaper_fallback" => c.wallpaper_fallback.clone(),
        _ => return None,
    })
}

fn set_theme_color(t: &mut Theme, key: &str, hex: &str) -> bool {
    let c = &mut t.colors;
    match key {
        "background" => c.background = hex.into(),
        "surface" => c.surface = hex.into(),
        "text" => c.text = hex.into(),
        "text_secondary" => c.text_secondary = hex.into(),
        "accent" => c.accent = hex.into(),
        "border" => c.border = hex.into(),
        "selection" => c.selection = hex.into(),
        "menu_background" => c.menu_background = hex.into(),
        "traffic_close" => c.traffic_close = hex.into(),
        "traffic_min" => c.traffic_min = hex.into(),
        "traffic_max" => c.traffic_max = hex.into(),
        "shadow" => c.shadow = hex.into(),
        "wallpaper_fallback" => c.wallpaper_fallback = hex.into(),
        _ => return false,
    }
    true
}

fn expand_home(s: &str) -> std::path::PathBuf {
    if let Some(rest) = s.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME") {
            return std::path::PathBuf::from(home).join(rest);
        }
    }
    std::path::PathBuf::from(s)
}

fn preset_slug(name: &str) -> String {
    let mut out = String::new();
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// Preset search dirs: user-saved first, then shipped
/// (/usr/share/markhor/themes installed, assets/themes in repo).
fn preset_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs = vec![markhor_core::config_dir().join("themes")];
    dirs.push("/usr/share/markhor/themes".into());
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent().and_then(|p| p.parent()).and_then(|p| p.parent()) {
            dirs.push(d.join("assets/themes"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join("assets/themes"));
    }
    dirs
}

fn list_presets() -> Vec<(String, std::path::PathBuf)> {
    let mut out: Vec<(String, std::path::PathBuf)> = Vec::new();
    for dir in preset_dirs() {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            let mut files: Vec<std::path::PathBuf> = rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().map(|e| e == "toml").unwrap_or(false))
                .collect();
            files.sort();
            for path in files {
                let name = std::fs::read_to_string(&path).ok()
                    .and_then(|tx| tx.parse::<toml::Table>().ok())
                    .and_then(|t| t.get("name").and_then(|v| v.as_str()).map(|s| s.to_string()))
                    .unwrap_or_else(|| path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
                if !out.iter().any(|(n, _)| n == &name) {
                    out.push((name, path));
                }
            }
        }
    }
    out
}

/// Parse + validate a preset document WITHOUT writing:
/// theme fields merge over the builtin for its mode, every
/// colour must be valid hex, every [metrics] key must be a
/// real metrics token. Returns (theme, metrics map).
fn parse_preset(text: &str) -> Result<(Theme, serde_json::Map<String, serde_json::Value>), String> {
    let table: toml::Table = text.parse().map_err(|e| format!("not valid TOML ({})", e))?;
    let mode = table.get("mode").and_then(|v| v.as_str()).unwrap_or("light").to_string();
    if mode != "light" && mode != "dark" && mode != "high-contrast" {
        return Err(format!("unknown mode '{}'", mode));
    }
    let mut metrics_map = serde_json::Map::new();
    if let Some(mt) = table.get("metrics") {
        let mt = mt.as_table().ok_or("[metrics] must be a table")?;
        let known = serde_json::to_value(markhor_theme::Metrics::default())
            .unwrap_or_default();
        let known = known.as_object().cloned().unwrap_or_default();
        for (k, v) in mt {
            if !known.contains_key(k) {
                return Err(format!("unknown metrics token '{}'", k));
            }
            let jv = serde_json::to_value(v.clone()).map_err(|e| e.to_string())?;
            if !(jv.is_number() || jv.is_boolean() || jv.is_string()) {
                return Err(format!("metrics token '{}' must be a scalar", k));
            }
            metrics_map.insert(k.clone(), jv);
        }
        // Type-check the merged metrics as a whole.
        let mut merged = known.clone();
        for (k, v) in &metrics_map {
            merged.insert(k.clone(), v.clone());
        }
        serde_json::from_value::<markhor_theme::Metrics>(serde_json::Value::Object(merged))
            .map_err(|e| format!("metrics type error: {}", e))?;
    }
    // Theme fields: strip [metrics], merge over builtin.
    let mut theme_table = table.clone();
    theme_table.remove("metrics");
    let base = Theme::builtin(&mode);
    let merged = serde_json::to_value(&base).unwrap_or_default();
    let file_json = serde_json::to_value(&theme_table).unwrap_or_default();
    let mut obj = merged.as_object().cloned().unwrap_or_default();
    if let Some(fo) = file_json.as_object() {
        for (k, v) in fo {
            obj.insert(k.clone(), v.clone());
        }
    }
    let mut theme: Theme = serde_json::from_value(serde_json::Value::Object(obj))
        .map_err(|e| format!("theme field error: {}", e))?;
    theme.metrics = None;
    for (key, _) in TE_COLORS {
        let hex = theme_color(&theme, key).unwrap_or_default();
        let norm = parse_hex_color(&hex)
            .ok_or_else(|| format!("colour {} is not valid hex: {}", key, hex))?;
        set_theme_color(&mut theme, key, &norm);
    }
    if !(0.0..=1.0).contains(&theme.colors.surface_alpha) {
        return Err("surface_alpha must be between 0 and 1".into());
    }
    Ok((theme, metrics_map))
}

/// Apply a validated preset: theme.toml via Theme::save,
/// metrics.toml replaced by the preset's [metrics] (a
/// complete set in shipped presets). Validation happens
/// first, so a bad file writes nothing.
fn apply_preset_text(text: &str) -> Result<String, String> {
    let (theme, metrics_map) = parse_preset(text)?;
    let name = theme.name.clone();
    theme.save().map_err(|e| format!("theme.toml write failed: {}", e))?;
    // v0.0.229: a preset's wallpaper is explicit, so it
    // goes through the wallpaper store (all Places) —
    // theme.toml's field alone no longer drives the
    // desktop when a store default exists.
    if !theme.wallpaper.is_empty() {
        let _ = markhor_theme::wallpaper::Store::load().apply(
            markhor_theme::wallpaper::Spec::image(&theme.wallpaper),
            markhor_theme::wallpaper::Scope::AllSpaces,
            0,
        );
        let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "reload-wallpaper"}));
    }
    markhor_core::write_toml_json(
        &markhor_core::config_file("metrics.toml"),
        &serde_json::Value::Object(metrics_map),
    ).map_err(|e| format!("metrics.toml write failed: {}", e))?;
    Ok(name)
}

/// Canonical preset document for the current effective
/// theme + metrics (complete set, sorted metrics keys,
/// floats rounded to 4dp) — export/import/export is
/// byte-stable.
fn export_preset_text(name: &str) -> String {
    let theme = Theme::load();
    let eff = theme.metrics();
    canonical_preset_text(name, &theme, &eff)
}

fn canonical_preset_text(name: &str, theme: &Theme, eff: &markhor_theme::Metrics) -> String {
    let mut out = String::new();
    out.push_str(&format!("# Markhor theme preset: {} (complete theme + metrics set).\n", name));
    out.push_str("# Apply from Settings > Theme Editor, or copy the theme fields to\n");
    out.push_str("# ~/.config/markhor/theme.toml and [metrics] to metrics.toml.\n");
    let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    out.push_str(&format!("name = \"{}\"\n", esc(name)));
    out.push_str(&format!("mode = \"{}\"\n", esc(&theme.mode)));
    out.push_str(&format!("icon_theme = \"{}\"\n", esc(&theme.icon_theme)));
    out.push_str(&format!("cursor_theme = \"{}\"\n", esc(&theme.cursor_theme)));
    out.push_str(&format!("cursor_size = {}\n", theme.cursor_size));
    // Export the effective wallpaper image (the store
    // wins over theme.toml's fallback field).
    let wp_file = markhor_theme::wallpaper::Store::load()
        .effective_default(theme)
        .image_file()
        .map(|f| f.to_string())
        .unwrap_or_else(|| theme.wallpaper.clone());
    out.push_str(&format!("wallpaper = \"{}\"\n", esc(&wp_file)));
    out.push_str(&format!("gtk_theme = \"{}\"\n", esc(&theme.gtk_theme)));
    out.push_str("\n[colors]\n");
    for (key, _) in TE_COLORS {
        if *key == "surface" {
            out.push_str(&format!("surface = \"{}\"\n", theme.colors.surface));
            out.push_str(&format!("surface_alpha = {}\n", fmt_toml_float(theme.colors.surface_alpha)));
            continue;
        }
        out.push_str(&format!("{} = \"{}\"\n", key, theme_color(theme, key).unwrap_or_default()));
    }
    out.push_str("\n[metrics]\n");
    let map = serde_json::to_value(eff).unwrap_or_default();
    if let Some(obj) = map.as_object() {
        let mut keys: Vec<&String> = obj.keys().collect();
        keys.sort();
        for k in keys {
            out.push_str(&format!("{} = {}\n", k, fmt_toml_value(&obj[k])));
        }
    }
    out
}

fn fmt_toml_float(v: f64) -> String {
    let r = (v * 10000.0).round() / 10000.0;
    if (r - r.round()).abs() < 0.00005 {
        format!("{:.1}", r)
    } else {
        let s = format!("{:.4}", r);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn fmt_toml_value(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else {
                fmt_toml_float(n.as_f64().unwrap_or(0.0))
            }
        }
        serde_json::Value::String(s) => {
            format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
        }
        _ => "\"\"".to_string(),
    }
}


fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--about-app") {
        if let Some(id) = args.get(i + 1) {
            run_about_app(id);
            return;
        }
    }
    let mut page = "appearance".to_string();
    if let Some(i) = args.iter().position(|a| a == "--page") {
        if let Some(p) = args.get(i + 1) {
            page = p.clone();
        }
    }
    let (conn, screen) = match markhor_x11::connect() {
        Ok(v) => v,
        Err(e) => {
            markhor_core::log("markhor-settings", &format!("connect failed: {}", e));
            std::process::exit(1);
        }
    };
    let root = markhor_x11::root(&conn, screen);
    let theme = LiveTheme::new();
    let ui = markhor_core::read_toml_json(&markhor_core::config_file("settings-ui.toml"));
    let sidebar_w = ui
        .get("sidebar_width")
        .and_then(|v| v.as_i64())
        .map(|v| v as i32)
        .unwrap_or(theme.metrics.sidebar_width);
    // Default fitted to the usable screen (appkit):
    // 800x620 at (120,90) ran under the Dock on 720p and
    // QEMU-class displays.
    let (win_x, win_y, win_w, win_h) = {
        let m = &theme.metrics;
        let (sw, sh) = markhor_x11::screen_size(&conn, screen);
        // Large text needs a larger window, not the
        // same 800px with everything truncated (font20
        // audit): +36px width per pt over the 11pt base,
        // fitted to the usable screen as before.
        let delta = (m.font_size - 11.0).max(0.0) as i32;
        markhor_appkit::fit_default_geometry(
            (sw as i32, sh as i32),
            (120, 80, 800 + delta * 38, 620 + delta * 12),
            m.panel_height + m.titlebar_height,
            m.dock_icon_size + 2 * m.dock_padding + 10 + m.dock_bottom_margin + m.spacing_md,
            m.spacing_md)
    };
    let win = markhor_x11::create_window_bg(
        &conn,
        root,
        win_x as i16,
        win_y as i16,
        win_w as u16,
        win_h as u16,
        EventMask::EXPOSURE
            | EventMask::BUTTON_PRESS
            | EventMask::BUTTON_RELEASE
            | EventMask::POINTER_MOTION
            | EventMask::KEY_PRESS
            | EventMask::STRUCTURE_NOTIFY,
        false,
        Some(theme.theme.colors.surface_pixel()),
    )
    .expect("settings window");
    markhor_x11::set_str_property(&conn, win, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), "System Settings");
    {
        let atoms = markhor_x11::Atoms::load(&conn).expect("atoms");
        markhor_x11::set_str_property(&conn, win, atoms.net_wm_name, atoms.utf8_string, "System Settings");
    }
    // WM_CLASS so the dock/panel can name us.
    // NOTE: the length must be the byte count of the data (21);
    // a hard-coded 19 panicked in x11rb 0.14's length assertion and
    // markhor-settings died before mapping (found by drag-proof).
    let wm_class: &[u8] = b"markhor-settings\0Settings\0";
    let _ = conn.change_property(PropMode::REPLACE, win, AtomEnum::WM_CLASS, AtomEnum::STRING, 8, wm_class.len() as u32, wm_class);
    markhor_appkit::set_size_hints(&conn, win, markhor_appkit::WindowSize::new(520, 400));
    markhor_appkit::advertise_wm_delete(&conn, win);
    let _ = conn.map_window(win);
    conn.flush().unwrap();

    let (snap_tx, snap_rx) = std::sync::mpsc::channel::<HostSnap>();
    let (job_tx, job_rx) = std::sync::mpsc::channel::<HostJobResult>();
    let menu = markhor_appkit::context_menu(&conn, screen);
    let clip = markhor_appkit::Clipboard::new(&conn, screen, root).expect("clipboard");
    let mut settings = Settings {
        conn,
        win,
        // Must match the created window size (fitted above): a
        // stale 780x540 here painted an L-shaped unpainted band
        // whenever no ConfigureNotify ever corrected it (found
        // in the v0.0.11 comp-off session capture — under the
        // compositor the band blended into the wallpaper and
        // hid; without one it renders black).
        w: win_w,
        h: win_h,
        icons: markhor_render::IconCache::new(&theme.theme.icon_theme.clone()),
        glyphs: markhor_render::GlyphCache::new(),
        theme,
        page,
        hits: Vec::new(),
        sidebar_w,
        drag_divider: None,
        // v0.0.227 proof fixture: seed a (possibly
        // multi-line) status so the status-band clip
        // gate can photograph the owner defect shape.
        status: std::env::var("MARKHOR_SETTINGS_TEST_STATUS")
            .unwrap_or_else(|_|
                "Changes apply immediately unless a page says otherwise"
                    .to_string()),
        status_detail: String::new(),
        about_cache: None,
        capture: None,
        search: String::new(),
        search_c: 0,
        search_all: false,
        focus_search: false,
        sidebar_scroll: 0,
        sb_drag: None,
        last_scroll: std::time::Instant::now(),
        notif_scroll: 0,
        notif_sb_drag: None,
        last_notif_scroll: std::time::Instant::now(),
        wp_sel: None,
        wp_scope_all: true,
        wp_space: 0,
        wp_root: (1280, 720),
        wp_pending: None,
        wp_log: String::new(),
        panel: None,
        panel_purpose: 0,
        panel_log: String::new(),
        update_status: String::new(), update_packages: Vec::new(),
        update_checked: false,
        storage_cache: Vec::new(),
        menu,
        clip,
        focused: None,
        cursors: None,
        applied_cursor: String::new(),
        scene: markhor_render::scene::Scene::new(),
        content_hits: Vec::new(),
        band_epochs: Vec::new(),
        content_epoch: 0,
        prev_snap: None,
        pending_dirty: None,
        frame_rows: Vec::new(),
        glyph_warned: std::collections::HashSet::new(),
        frame_sb: None,
        content_painted: false,
        content_scroll: 0,
        content_h: 0,
        content_bottom: 0,
        last_content_scroll: std::time::Instant::now(),
        content_sb_drag: None,
        keymap: None,
        viewport_log: String::new(),
        layout_log: String::new(),
        sidebar_label_w: 0,
        sidebar_label_key: (String::new(), 0),
        sidebar_log: String::new(),
        te_selected: "accent".to_string(),
        te_hex: theme_color(&Theme::load(), "accent").unwrap_or_default(),
        te_hex_c: 7,
        te_name: String::new(),
        te_name_c: 0,
        te_focus: None,
        te_snapshot: None,
        te_drag: None,
        lines_log: Vec::new(),
        modal: None,
        host_epoch: 0,
        wifi_pw: String::new(), wifi_pw_c: 0, wifi_sel: String::new(),
        new_user: String::new(), new_user_c: 0,
        manual_time: String::new(), manual_time_c: 0,
        full_name: String::new(), full_name_c: 0,
        hotspot_ssid: String::new(), hotspot_ssid_c: 0,
        hotspot_pw: String::new(), hotspot_pw_c: 0,
        proxy_host: String::new(), proxy_host_c: 0,
        proxy_port: String::new(), proxy_port_c: 0,
        printer_name: String::new(), printer_name_c: 0,
        printer_uri: String::new(), printer_uri_c: 0,
        login_greeting: markhor_core::login::LoginCfg::load().greeting, login_greeting_c: 0,
        user_sel: String::new(), dt_sel: None, dt_now_cache: (0, String::new()),
        dbl_last: None, dbl_result: String::new(), charge_pending: None,
        host_focus: None, host_drag: None,
        confirm_action: None, confirm_seen: None, confirm_label: String::new(),
        disp_confirm: None, disp_confirm_secs: 0,
        host_snap: None, snap_loading: None,
        snap_tx, snap_rx, job_tx, job_rx,
        host_busy: None, storage_sel: String::new(),
        disk_label: String::new(), disk_label_c: 0,
        luks_pw: String::new(), luks_pw_c: 0,
        host_geom_last: std::collections::HashMap::new(),
        motion_start: std::time::Instant::now(),
        mouse_test: None, mouse_pos: None, mouse_speed: 0.0, mouse_last: None,
        wifi_cache: None, bt_cache: None, disks_cache: None,
        home_usage_cache: None,
        sample_cache: std::collections::HashMap::new(),
        host_last_tick: std::time::Instant::now(),
        thumb_cache: std::collections::HashMap::new(),
        wp_sources: Vec::new(), paint_band: None,
        modal_icons: None, page_anim: None, modal_anim: None, switch_anim: None, switch_seen: std::collections::HashMap::new(),
    };
    settings.draw();
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("File".into(), vec![("Check for Updates".into(), "update:check".into()), ("Open Markhor Store".into(), "update:store".into())]),
        ("Edit".into(), vec![("Find Setting".into(), "focus-search".into()), ("Copy Status".into(), "copy-status".into())]),
        ("View".into(), vec![("General".into(), "page:general".into()), ("Appearance".into(), "page:appearance".into()), ("Wallpaper".into(), "page:wallpaper".into()), ("Storage".into(), "page:storage".into())]),
        ("Help".into(), vec![("About System Settings".into(), "about".into())]),
    ];
    markhor_appkit::appmenu::publish(&settings.conn, settings.win, &menubar);
    println!("SETTINGS_READY");
    markhor_core::log("markhor-settings", "SETTINGS_READY");

    loop {
        if settings.theme.poll() {
            settings.draw();
        }
        // v0.0.214: motion preview / display revert
        // countdown / Date & Time clock.
        settings.host_tick();
        // v0.1.4 stage 2 animation tick: paced frames while
        // a page/modal/switch run is owed, nothing at idle.
        let animating = settings.theme.metrics.animations_on() && (
            settings.page_anim.as_ref().map(|e| e.active()).unwrap_or(false)
            || settings.modal_anim.as_ref().map(|e| e.active()).unwrap_or(false)
            || settings.switch_anim.as_ref().map(|a| a.2.active()).unwrap_or(false));
        if animating {
            let iv = settings.theme.metrics.frame_interval_ms(false);
            let due = settings.page_anim.as_ref().map(|e| e.due(iv)).unwrap_or(false)
                || settings.modal_anim.as_ref().map(|e| e.due(iv)).unwrap_or(false)
                || settings.switch_anim.as_ref().map(|a| a.2.due(iv)).unwrap_or(false);
            if due { settings.draw(); }
        }
        let event = match settings.conn.poll_for_event() {
            Ok(Some(e)) => e,
            Ok(None) => {
                // Socket wait, not sleep (perf 2026-12-23):
                // input wakes instantly, tick cadence kept.
                markhor_x11::wait_readable(&settings.conn,
                    if animating { settings.theme.metrics.frame_interval_ms(false) } else { 30 });
                continue;
            }
            Err(_) => break,
        };
        if markhor_appkit::wm_delete_window_of(&settings.conn, &event).is_some() {
            println!("WM_DELETE_CLOSE app=settings");
            break;
        }
        settings.clip.handle_event(&settings.conn, &event);
        // v0.0.212: while the selection modal is up
        // it owns input — context menu / app menu
        // actions must not change the page beneath.
        if settings.modal.is_none() && settings.panel.is_none() && settings.menu.is_open() {
            match settings.menu.handle_event(&settings.conn, &event) {
                markhor_appkit::menu::Outcome::Action(a) => { settings.dispatch(&a); let _ = settings.conn.flush(); continue; }
                markhor_appkit::menu::Outcome::Closed | markhor_appkit::menu::Outcome::Consumed => { settings.draw(); let _ = settings.conn.flush(); continue; }
                markhor_appkit::menu::Outcome::Ignored => {}
            }
        }
        if settings.modal.is_none() && settings.panel.is_none() {
            if let Some(action) = markhor_appkit::appmenu::action_for(&settings.conn, &menubar, &event) {
            settings.dispatch(&action);
            let _ = settings.conn.flush();
            continue;
            }
        }
        match event {
            Event::Expose(e) => {
                if e.window == settings.win {
                    settings.scene.note_expose(e.x as i32, e.y as i32, e.width as i32, e.height as i32);
                    if e.count == 0 {
                        settings.draw();
                    }
                }
            }
            Event::ConfigureNotify(e) => {
                if e.window == settings.win {
                    settings.w = e.width as i32;
                    settings.h = e.height as i32;
                    settings.draw();
                }
            }
            Event::KeyPress(e) => {
                let plain_key = settings.key_decode(e.detail, 0);
                let is_tab_key = plain_key == Some(markhor_appkit::Key::Tab)
                    || e.detail == 23;
                let is_enter_key = plain_key == Some(markhor_appkit::Key::Enter)
                    || e.detail == 36 || e.detail == 65;
                if settings.panel.is_some() {
                    settings.panel_key(e.detail, u16::from(e.state));
                } else if settings.modal.is_some() {
                    // v0.0.212 modal keys take precedence.
                    settings.modal_key(e.detail, u16::from(e.state));
                } else if settings.capture.is_none()
                    && settings.host_focus.is_some()
                    && !is_tab_key
                {
                    // v0.0.214 host text fields (Wi-Fi
                    // password masked, new user, manual
                    // time). Enter runs the page action.
                    if let Some(key) = settings.key_decode(e.detail, u16::from(e.state)) {
                        let field = settings.host_focus.unwrap();
                        if key == markhor_appkit::Key::Enter {
                            match field {
                                "wifi-pw" => settings.dispatch("host:wifi-connect"),
                                "new-user" => settings.dispatch("host:user-add"),
                                "disk-label" => settings.dispatch("host:disk-label-apply"),
                                "luks-pw" => settings.dispatch("host:luks-unlock"),
                                "full-name" => settings.dispatch("host:user-fullname"),
                                "hotspot-ssid" | "hotspot-pw" => settings.dispatch("host:hotspot-start"),
                                "proxy-host" | "proxy-port" => settings.dispatch("host:proxy-apply"),
                                "printer-name" | "printer-uri" => settings.dispatch("host:printer-add-lpadmin"),
                                "login-greeting" => settings.dispatch("login-greeting-save"),
                                _ => settings.dispatch("host:set-time"),
                            }
                        } else if key == markhor_appkit::Key::Escape {
                            settings.host_focus = None;
                            settings.host_epoch += 1;
                            settings.draw();
                        } else {
                            let (text, cursor) = match field {
                                "wifi-pw" => (&mut settings.wifi_pw, &mut settings.wifi_pw_c),
                                "new-user" => (&mut settings.new_user, &mut settings.new_user_c),
                                "disk-label" => (&mut settings.disk_label, &mut settings.disk_label_c),
                                "luks-pw" => (&mut settings.luks_pw, &mut settings.luks_pw_c),
                                "full-name" => (&mut settings.full_name, &mut settings.full_name_c),
                                "hotspot-ssid" => (&mut settings.hotspot_ssid, &mut settings.hotspot_ssid_c),
                                "hotspot-pw" => (&mut settings.hotspot_pw, &mut settings.hotspot_pw_c),
                                "proxy-host" => (&mut settings.proxy_host, &mut settings.proxy_host_c),
                                "proxy-port" => (&mut settings.proxy_port, &mut settings.proxy_port_c),
                                "printer-name" => (&mut settings.printer_name, &mut settings.printer_name_c),
                                "printer-uri" => (&mut settings.printer_uri, &mut settings.printer_uri_c),
                                "login-greeting" => (&mut settings.login_greeting, &mut settings.login_greeting_c),
                                _ => (&mut settings.manual_time, &mut settings.manual_time_c),
                            };
                            if markhor_appkit::edit_line(text, cursor, &key) {
                                settings.host_epoch += 1;
                                settings.draw();
                            }
                        }
                    }
                } else if settings.capture.is_none()
                    && settings.page == "theme-editor"
                    && settings.te_focus.is_some()
                    && !is_tab_key
                {
                    // v0.0.158 Theme Editor text fields (hex /
                    // preset name / export-import path). Enter
                    // commits the field's action; Esc unfocuses.
                    if let Some(key) = settings.key_decode(e.detail, u16::from(e.state)) {
                        let field = settings.te_focus.unwrap();
                        if key == markhor_appkit::Key::Enter {
                            match field {
                                "name" => settings.dispatch("te-save-preset"),
                                _ => settings.dispatch("te-hex-apply"),
                            }
                        } else if key == markhor_appkit::Key::Escape {
                            settings.te_focus = None;
                            settings.draw();
                        } else {
                            let (text, cursor) = match field {
                                "name" => (&mut settings.te_name, &mut settings.te_name_c),
                                _ => (&mut settings.te_hex, &mut settings.te_hex_c),
                            };
                            if markhor_appkit::edit_line(text, cursor, &key) {
                                settings.draw();
                            }
                        }
                    }
                } else if settings.capture.is_some() {
                    settings.handle_capture_key(e.detail, u16::from(e.state));
                } else if is_tab_key && u16::from(e.state) & (4 | 64) == 0 {
                    // v0.0.20 Tab / Shift+Tab over sidebar + page controls.
                    // Every filtered page, not only the rows
                    // currently painted (18 pages were
                    // unreachable by Tab), then page controls.
                    let q = settings.search.to_lowercase();
                    let mut order: Vec<String> = vec!["field:search".into()];
                    for (id, label, _) in PAGES.iter()
                        .filter(|(id, label, _)| page_matches(id, label, &q))
                    {
                        let _ = label;
                        order.push(format!("page:{}", id));
                    }
                    for hh in &settings.hits {
                        if hh.action.starts_with("page:")
                            || hh.action == "field:search" { continue; }
                        if !order.contains(&hh.action) { order.push(hh.action.clone()); }
                    }
                    if !order.is_empty() {
                        let cur = settings.focused.as_ref().and_then(|f| order.iter().position(|a| a == f));
                        let backwards = u16::from(e.state) & 1 != 0;
                        let next = match cur {
                            None => if backwards { order.len() - 1 } else { 0 },
                            Some(i) => if backwards { (i + order.len() - 1) % order.len() } else { (i + 1) % order.len() },
                        };
                        let action = order[next].clone();
                        println!("FOCUS app=settings action={}", action);
                        settings.focused = Some(action.clone());
                        if let Some(pid) = action.strip_prefix("page:") {
                            // Scroll the focused row into view.
                            let q2 = settings.search.to_lowercase();
                            if let Some(idx) = PAGES.iter()
                                .filter(|(id, label, _)| page_matches(id, label, &q2))
                                .position(|(id, _, _)| *id == pid)
                            {
                                let mm = &settings.theme.metrics;
                                let pitch = sidebar_row_pitch(mm);
                                let top = sidebar_list_top(mm);
                                let row_y = idx as i32 * pitch;
                                let view_h = (settings.h - top - 4).max(pitch);
                                if row_y < settings.sidebar_scroll {
                                    settings.sidebar_scroll = row_y;
                                } else if row_y + pitch > settings.sidebar_scroll + view_h {
                                    settings.sidebar_scroll = row_y + pitch - view_h;
                                }
                            }
                        }
                        if action == "field:search" {
                            settings.dispatch(&action);
                        } else {
                            settings.focus_search = false;
                            settings.draw();
                        }
                    }
                } else if is_enter_key
                    && u16::from(e.state) & (4 | 64) == 0
                    && settings.focused.as_deref().map(|a| a != "field:search").unwrap_or(false)
                {
                    let action = settings.focused.clone().unwrap();
                    println!("CONTROL_ACTIVATE app=settings action={}", action);
                    settings.dispatch(&action);
                } else if u16::from(e.state) & (64 | 4) == 0
                    && matches!(settings.key_decode(e.detail, 0),
                        Some(markhor_appkit::Key::PageDown | markhor_appkit::Key::PageUp))
                    || (u16::from(e.state) & (64 | 4) == 0 && !settings.focus_search
                        && matches!(settings.key_decode(e.detail, 0),
                            Some(markhor_appkit::Key::Home | markhor_appkit::Key::End)))
                {
                    // Dev wallpaper-scroll fix: keyboard
                    // content scroll on every page (was
                    // wheel/scrollbar only; Home/End stay
                    // text keys while search is focused).
                    if let Some(key) = settings.key_decode(e.detail, 0) {
                        let max_off = content_scroll_max(
                            settings.h, &settings.theme.metrics, settings.content_h);
                        if let Some(next) = content_key_scroll(
                            &key, settings.content_scroll, max_off,
                            settings.h, &settings.theme.metrics)
                        {
                            settings.content_scroll = next;
                            settings.last_content_scroll = std::time::Instant::now();
                            println!("SETTINGS_CONTENT_SCROLL offset={} max={} content_h={} via=key",
                                settings.content_scroll, max_off, settings.content_h);
                            settings.draw();
                        }
                    }
                } else if u16::from(e.state) & (64 | 4) != 0 {
                    match settings.key_decode(e.detail, 0) {
                        Some(markhor_appkit::Key::Char('f')) => { settings.focus_search = true; settings.draw(); }
                        Some(markhor_appkit::Key::Char('a')) if settings.focus_search => {
                            settings.search_all = true;
                            settings.search_c = settings.search.len();
                            settings.draw();
                        }
                        Some(markhor_appkit::Key::Char('c')) => settings.dispatch("copy-status"),
                        _ => {}
                    }
                } else if settings.focus_search {
                    if let Some(key) = settings.key_decode(e.detail, u16::from(e.state)) {
                        if key == markhor_appkit::Key::Enter {
                            let q = settings.search.to_lowercase();
                            if let Some((id, label, _)) = PAGES.iter().find(|(id, label, _)| page_matches(id, label, &q)) {
                                println!("SETTINGS_SEARCH query={} page={}", settings.search, id);
                                let _ = label;
                                settings.page = id.to_string();
                            }
                            settings.draw();
                        } else if {
                            if settings.search_all {
                                settings.search_all = false;
                                match &key {
                                    markhor_appkit::Key::Backspace
                                    | markhor_appkit::Key::Delete => {
                                        settings.search.clear();
                                        settings.search_c = 0;
                                        settings.sidebar_scroll = 0;
                                        settings.draw();
                                        false
                                    }
                                    markhor_appkit::Key::Char(_) => {
                                        settings.search.clear();
                                        settings.search_c = 0;
                                        markhor_appkit::edit_line(&mut settings.search, &mut settings.search_c, &key)
                                    }
                                    _ => markhor_appkit::edit_line(&mut settings.search, &mut settings.search_c, &key),
                                }
                            } else {
                                markhor_appkit::edit_line(&mut settings.search, &mut settings.search_c, &key)
                            }
                        } {
                            settings.sidebar_scroll = 0;
                            println!("SETTINGS_SEARCH_QUERY {}", settings.search);
                            settings.draw();
                        } else if key == markhor_appkit::Key::Left || key == markhor_appkit::Key::Right || key == markhor_appkit::Key::Home || key == markhor_appkit::Key::End {
                            let _ = markhor_appkit::edit_line(&mut settings.search, &mut settings.search_c, &key);
                            settings.draw();
                        }
                    }
                }
            }
            Event::ButtonPress(e) => {
                settings.focused = None;
                let (x, y) = (e.event_x as i32, e.event_y as i32);
                if settings.panel.is_some() {
                    settings.panel_press(x, y, e.detail);
                } else if settings.modal.is_some() {
                    // v0.0.212 modal hits take precedence
                    // (wheel scrolls its list; click
                    // outside cancels).
                    settings.modal_press(x, y, e.detail);
                } else
                if e.detail == 4 || e.detail == 5 {
                    // v0.0.94: wheel over the Notifications
                    // per-app list (rows + thumb gutter)
                    // scrolls that list only, 3 rows/notch
                    // via scroll_factor, clamped at both
                    // ends; wheel over Do Not Disturb or
                    // below the list scrolls nothing and
                    // never toggles a switch.
                    let notif_track_h = (notif_visible_rows(settings.h, &settings.theme.metrics) - 1) * notif_pitch(&settings.theme.metrics) + notif_row_h(&settings.theme.metrics);
                    let vp_shift = content_viewport(settings.w, settings.h,
                        settings.eff_sidebar_w(&settings.theme.metrics), &settings.theme.metrics).offset
                        - settings.content_scroll;
                    let over_notif = settings.page == "notifications"
                        && x >= content_column(settings.w, settings.eff_sidebar_w(&settings.theme.metrics),
                            &settings.theme.metrics).0
                        && y >= NOTIF_TOP + vp_shift
                        && y < NOTIF_TOP + vp_shift + notif_track_h;
                    if over_notif {
                        let max_off = notif_max_off(settings.h, seen_notify_apps().len(), &settings.theme.metrics);
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * settings.theme.metrics.scroll_factor()) as i32;
                        settings.notif_scroll = (settings.notif_scroll + delta).clamp(0, max_off);
                        settings.last_notif_scroll = std::time::Instant::now();
                        println!("SETTINGS_NOTIF_SCROLL offset={} max={}", settings.notif_scroll, max_off);
                        settings.draw();
                    } else if x >= settings.eff_sidebar_w(&settings.theme.metrics) {
                        // v0.0.153: wheel over the content
                        // pane scrolls the page (clamped;
                        // pages that fit scroll nothing).
                        let max_off = content_scroll_max(
                            settings.h, &settings.theme.metrics, settings.content_h);
                        let step = content_wheel_step(
                            &settings.theme.metrics);
                        settings.content_scroll = (settings.content_scroll
                            + if e.detail == 5 { step } else { -step })
                            .clamp(0, max_off);
                        settings.last_content_scroll =
                            std::time::Instant::now();
                        println!("SETTINGS_CONTENT_SCROLL offset={} max={} content_h={}",
                            settings.content_scroll, max_off,
                            settings.content_h);
                        settings.draw();
                    } else if x < settings.eff_sidebar_w(&settings.theme.metrics) {
                        // v0.0.70: clamped at both ends (was
                        // clamped only in draw).
                        let max_off = (settings.visible_page_count() as i32
                            * sidebar_row_pitch(&settings.theme.metrics) - (settings.h - sidebar_list_top(&settings.theme.metrics) - 4)).max(0);
                        let step = sidebar_wheel_step(
                            &settings.theme.metrics);
                        settings.sidebar_scroll = (settings.sidebar_scroll
                            + if e.detail == 5 { step } else { -step })
                            .clamp(0, max_off);
                        settings.last_scroll = std::time::Instant::now();
                        println!("SETTINGS_SCROLL offset={} max={}", settings.sidebar_scroll, max_off);
                        settings.draw();
                    }
                } else if e.detail == 3 {
                    // Sidebar row context menu: open page / copy name.
                    if let Some(hit) = settings.hits.iter().find(|h| x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h).cloned() {
                        if hit.action.starts_with("page:") {
                            settings.menu.open(&settings.conn, e.root_x as i32, e.root_y as i32, vec![
                                markhor_appkit::MenuItem::new("Open", &hit.action),
                                markhor_appkit::MenuItem::new("Copy Status", "copy-status"),
                            ]);
                            println!("SETTINGS_MENU action={}", hit.action);
                        }
                    }
                } else if e.detail == 1 && settings.host_slider_press(x, y) {
                    // v0.0.214 volume/brightness slider press/drag.
                } else if e.detail == 1 && settings.page == "theme-editor"
                    && settings.te_slider_press(x, y) {
                    // v0.0.158 slider press/drag (value from x).
                } else if e.detail == 1
                    && (settings.content_scrollbar_press(x, y)
                        || settings.sidebar_scrollbar_press(x, y)
                        || settings.notif_scrollbar_press(x, y)) {
                    // v0.0.70/v0.0.94/v0.0.95: scrollbar gutters before
                    // row/switch hits and before the divider drag.
                } else if settings.eff_sidebar_w(&settings.theme.metrics) >= settings.sidebar_w && (x - settings.eff_sidebar_w(&settings.theme.metrics)).abs() <= settings.theme.metrics.divider_grab_half_width {
                    settings.drag_divider = Some(x);
                } else if let Some(hit) = settings.hits.iter().find(|h| x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h).cloned() {
                    if !hit.action.starts_with("te-field:") {
                        settings.te_focus = None;
                    }
                    if !hit.action.starts_with("host-field:") {
                        settings.host_focus = None;
                    }
                    settings.dispatch(&hit.action);
                }
            }
            Event::MotionNotify(e) => {
                if settings.panel.is_some() {
                    continue;
                }
                if settings.modal.is_some() {
                    // v0.0.224: modal list thumb drag is
                    // live under the modal; other drags
                    // stay blocked.
                    let drag = settings.modal.as_ref().and_then(|m| m.sb_drag);
                    if let Some((grab, track_y, track_h, thumb_h, max_off)) = drag {
                        let next = markhor_appkit::scrollbar_drag_scroll(
                            e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                        let mut changed = false;
                        if let Some(m) = &mut settings.modal {
                            m.last_scroll = std::time::Instant::now();
                            if next != m.scroll {
                                m.scroll = next;
                                changed = true;
                            }
                        }
                        if changed {
                            println!("SETTINGS_MODAL_SB_DRAG offset={} max={}", next, max_off);
                            settings.draw();
                        }
                    }
                    continue;
                }
                // v0.0.20 cursors: ew-resize over/while dragging the
                // sidebar divider, I-beam over search, else default
                // (cursor_* tokens).
                {
                    let (mx, my) = (e.event_x as i32, e.event_y as i32);
                    let m = settings.theme.metrics.clone();
                    let name = if settings.drag_divider.is_some()
                        || (settings.eff_sidebar_w(&m) >= settings.sidebar_w && (mx - settings.eff_sidebar_w(&m)).abs() <= m.divider_grab_half_width)
                    {
                        m.cursor_divider_v.clone()
                    } else if settings.hits.iter().any(|hh| hh.action == "field:search" && mx >= hh.x && mx < hh.x + hh.w && my >= hh.y && my < hh.y + hh.h) {
                        m.cursor_text.clone()
                    } else {
                        m.cursor_default.clone()
                    };
                    let theme = settings.theme.theme.clone();
                    markhor_appkit::apply_cursor_name(&settings.conn, settings.win, &name, &theme, &mut settings.cursors, &mut settings.applied_cursor);
                }
                // v0.0.214 pointer test area: track
                // position + speed inside the box
                // (content coords -> window coords via
                // the same viewport offset hits use).
                if settings.page == "mouse" && settings.host_drag.is_none()
                    && settings.drag_divider.is_none()
                {
                    if let Some((tx, ty, tw, th)) = settings.mouse_test {
                        let vp = content_viewport(settings.w, settings.h,
                            settings.eff_sidebar_w(&settings.theme.metrics), &settings.theme.metrics);
                        let shift = vp.offset - settings.content_scroll;
                        let (mx, my) = (e.event_x as i32, e.event_y as i32);
                        let cy = my - shift;
                        if mx >= tx && mx < tx + tw && cy >= ty && cy < ty + th {
                            let now = std::time::Instant::now();
                            if let Some((lx, ly, at)) = settings.mouse_last {
                                let dt = now.duration_since(at).as_secs_f64();
                                if dt > 0.001 {
                                    let dist = (((mx - lx) as f64).powi(2)
                                        + ((cy - ly) as f64).powi(2)).sqrt();
                                    settings.mouse_speed = dist / dt;
                                }
                            }
                            settings.mouse_last = Some((mx, cy, now));
                            let moved = settings.mouse_pos
                                .map(|(ox, oy)| (mx - ox).abs() + (cy - oy).abs() > 3)
                                .unwrap_or(true);
                            settings.mouse_pos = Some((mx, cy));
                            if moved {
                                settings.host_epoch += 1;
                                settings.draw();
                            }
                        }
                    }
                }
                // v0.0.70: scrollbar thumb drag scrolls live
                // 1:1 (grab offset preserved, no jump).
                if let Some((action, track_x, track_w)) = settings.host_drag.clone() {
                    settings.host_slider_apply(&action, track_x, track_w,
                        e.event_x as i32);
                } else if let Some((action, track_x, track_w)) = settings.te_drag.clone() {
                    settings.te_slider_apply(&action, track_x, track_w, e.event_x as i32);
                    settings.theme.poll();
                    settings.draw();
                } else if let Some((grab, track_y, track_h, thumb_h, max_off)) = settings.content_sb_drag {
                    // v0.0.224: content thumb drag, 1:1.
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    settings.last_content_scroll = std::time::Instant::now();
                    if next != settings.content_scroll {
                        settings.content_scroll = next;
                        println!("SETTINGS_CONTENT_SB_DRAG offset={} max={}", next, max_off);
                        settings.draw();
                    }
                } else if let Some((grab, track_y, track_h, thumb_h, max_off)) = settings.notif_sb_drag {
                    // v0.0.94: Notifications thumb drag, 1:1.
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    settings.last_notif_scroll = std::time::Instant::now();
                    if next != settings.notif_scroll {
                        settings.notif_scroll = next;
                        println!("SETTINGS_NOTIF_SB_DRAG offset={} max={}", next, max_off);
                        settings.draw();
                    }
                } else if let Some((grab, track_y, track_h, thumb_h, max_off)) = settings.sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    settings.last_scroll = std::time::Instant::now();
                    if next != settings.sidebar_scroll {
                        settings.sidebar_scroll = next;
                        println!("SETTINGS_SB_DRAG offset={} max={}", next, max_off);
                        settings.draw();
                    }
                } else if let Some(start) = settings.drag_divider {
                    let _ = start;
                    let nx = (e.event_x as i32).clamp(settings.theme.metrics.settings_sidebar_min_width, settings.theme.metrics.settings_sidebar_max_width);
                    if nx != settings.sidebar_w {
                        settings.sidebar_w = nx;
                        settings.draw();
                    }
                }
            }
            Event::ButtonRelease(e) => {
                if settings.panel.is_some() {
                    continue;
                }
                if settings.modal.is_some() {
                    if e.detail == 1 {
                        let taken = settings.modal.as_mut()
                            .and_then(|m| m.sb_drag.take().map(|d| (d.4, m.scroll)));
                        if let Some((max_off, offset)) = taken {
                            if let Some(m) = &mut settings.modal {
                                m.last_scroll = std::time::Instant::now();
                            }
                            println!("SETTINGS_MODAL_SB_DRAG_END offset={} max={}", offset, max_off);
                            settings.draw();
                        }
                    }
                    continue;
                }
                if e.detail == 1 && settings.host_drag.take().is_some() {
                    println!("SETTINGS_HOST_SLIDER_END");
                    settings.charge_limit_commit();
                    settings.host_epoch += 1;
                    settings.draw();
                }
                if e.detail == 1 && settings.te_drag.take().is_some() {
                    println!("SETTINGS_TE_SLIDER_END");
                    settings.draw();
                }
                if e.detail == 1 {
                    if let Some((_, _, _, _, max_off)) = settings.content_sb_drag.take() {
                        settings.last_content_scroll = std::time::Instant::now();
                        println!("SETTINGS_CONTENT_SB_DRAG_END offset={} max={}", settings.content_scroll, max_off);
                        settings.draw();
                    }
                    if let Some((_, _, _, _, max_off)) = settings.notif_sb_drag.take() {
                        settings.last_notif_scroll = std::time::Instant::now();
                        println!("SETTINGS_NOTIF_SB_DRAG_END offset={} max={}", settings.notif_scroll, max_off);
                        settings.draw();
                    }
                    if let Some((_, _, _, _, max_off)) = settings.sb_drag.take() {
                        settings.last_scroll = std::time::Instant::now();
                        println!("SETTINGS_SB_DRAG_END offset={} max={}", settings.sidebar_scroll, max_off);
                        settings.draw();
                    }
                }
                if settings.drag_divider.take().is_some() {
                    let v = serde_json::json!({"sidebar_width": settings.sidebar_w});
                    let _ = markhor_core::write_toml_json(&markhor_core::config_file("settings-ui.toml"), &v);
                }
            }
            Event::ClientMessage(e) => {
                let atoms_present = e.type_ != 0;
                let _ = atoms_present;
            }
            _ => {}
        }
        let _ = settings.conn.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn about_app_line_bound_geometry() {
        // 480-wide dialog, lines at x=116, default
        // spacing_xl=24: box is 340 wide, ending at
        // 456 — the comment's content width (w-140),
        // 24 before the right edge.
        assert_eq!(about_app_line_max_w(480, 24), 340.0);
        assert_eq!(116.0 + about_app_line_max_w(480, 24), 456.0);
        // Larger spacing shrinks the box; degenerate
        // spacing clamps at zero.
        assert_eq!(about_app_line_max_w(480, 40), 324.0);
        assert_eq!(about_app_line_max_w(480, 500), 0.0);
    }

    #[test]
    fn about_app_dialog_grows_and_caps() {
        // Short comment: exact old geometry.
        let g = about_app_layout(480, 30, 8, 686);
        assert_eq!((g.h, g.version_y, g.footer_y, g.licence_y),
                   (320, 132, 176, 200));
        assert_eq!(g.comment_scroll_max, 0);
        // Long comment (10 lines at default, h=150):
        // dialog grows, everything below shifts.
        let g = about_app_layout(480, 150, 8, 686);
        assert_eq!(g.version_y, 68 + 158);
        assert_eq!(g.h, g.licence_y + 120);
        assert!(g.h > 320 && g.comment_scroll_max == 0);
        assert_eq!(g.comment_view_h, 150);
        // Huge comment: height caps at the caller's
        // cap (800 screen less titlebar/margin/Dock
        // reserve = 686), comment scrolls instead of
        // truncating, Close/footer stay pinned.
        let g = about_app_layout(480, 2000, 8, 686);
        assert_eq!(g.h, 686);
        assert_eq!(g.licence_y, 686 - 120);
        assert!(g.comment_view_h > 0);
        assert_eq!(g.comment_scroll_max, 2000 - g.comment_view_h);
        assert_eq!(g.version_y - 8 - 68, g.comment_view_h);
        // Width caps at a narrow screen.
        assert_eq!(about_app_width(285, 24, 16, 1280), 480);
        assert_eq!(about_app_width(440, 24, 16, 1280), 488);
        assert_eq!(about_app_width(440, 24, 16, 500), 468);
    }

    #[test]
    fn about_key_scroll_steps_and_clamps() {
        // line 23, page 422, max 4058 (the v0.0.162
        // huge-comment geometry at font_size 17).
        assert_eq!(about_key_scroll(0xff54, 0, 4058, 23, 422), Some(23));
        assert_eq!(about_key_scroll(0xff52, 23, 4058, 23, 422), Some(0));
        assert_eq!(about_key_scroll(0xff56, 0, 4058, 23, 422), Some(422));
        assert_eq!(about_key_scroll(0xff55, 422, 4058, 23, 422), Some(0));
        assert_eq!(about_key_scroll(0xff57, 0, 4058, 23, 422), Some(4058));
        assert_eq!(about_key_scroll(0xff50, 4058, 4058, 23, 422), Some(0));
        // Clamped at both ends; non-scroll keys ignored.
        assert_eq!(about_key_scroll(0xff54, 4058, 4058, 23, 422), Some(4058));
        assert_eq!(about_key_scroll(0xff52, 0, 4058, 23, 422), Some(0));
        assert_eq!(about_key_scroll(0xff56, 4000, 4058, 23, 422), Some(4058));
        assert_eq!(about_key_scroll(0x0061, 0, 4058, 23, 422), None);
        assert_eq!(about_key_scroll(0xff1b, 0, 4058, 23, 422), None);
    }

    #[test]
    fn motion_stepper_layout_geometry() {
        // Default cw 520, small labels/values under
        // the old boxes: exact pre-v238 geometry.
        let g = motion_stepper_layout(8, 520, 85, 70, 4, 8, 24);
        assert_eq!((g.cols, g.rows, g.cell, g.col_pitch), (2, 4, 260, 260));
        assert_eq!((g.label_col, g.minus_off, g.value_off, g.value_box, g.plus_off),
                   (110, 114, 144, 86, 234));
        assert_eq!((g.pitch, g.end), (36, 520));
        // Default measured ink (label 98, value 87
        // in the old 86 box): label column yields
        // 1 px of slack, still two columns, value
        // whole, plus buttons unmoved (+234).
        let g = motion_stepper_layout(8, 520, 98, 87, 4, 8, 24);
        assert_eq!((g.cols, g.cell, g.label_col, g.value_box, g.plus_off),
                   (2, 260, 109, 87, 234));
        // font17/800 widened sidebar: cw ~470,
        // measured label 120 / value 105 — one
        // column of eight, whole, inside cw.
        let g = motion_stepper_layout(8, 470, 120, 105, 4, 8, 30);
        assert_eq!((g.cols, g.rows), (1, 8));
        assert_eq!((g.label_col, g.value_box, g.cell, g.end, g.pitch),
                   (120, 105, 289, 289, 38));
        assert!(g.end <= 470);
        // Wide window: two measured columns return.
        let g = motion_stepper_layout(8, 700, 120, 105, 4, 8, 30);
        assert_eq!((g.cols, g.rows, g.col_pitch, g.end), (2, 4, 350, 639));
        // Degenerate narrow: still one column, no
        // negative geometry (labels ellipsise).
        let g = motion_stepper_layout(8, 200, 120, 105, 4, 8, 30);
        assert_eq!(g.cols, 1);
        assert!(g.cell > 0 && g.label_col >= 120 && g.value_box >= 105);
    }

    #[test]
    fn switch_wrap_layout_geometry() {
        // Single line (default font: lh 15 in control
        // 24; font17: lh 23 in control 30): no extra,
        // first line centred on the control span.
        assert_eq!(switch_wrap_layout(1, 15, 24), (4, 15, 0));
        assert_eq!(switch_wrap_layout(1, 23, 30), (3, 23, 0));
        // Wrapped two lines at font17: first line
        // stays on the control line, block 46, rows
        // below shift by one line (23) so the gap to
        // the next row equals the single-line gap
        // (form pitch 54 - lh 23 = 31; pitch 77 - 46).
        assert_eq!(switch_wrap_layout(2, 23, 30), (3, 46, 23));
        assert_eq!(54 + 23 - 46, 54 - 23);
        // Three lines / degenerate inputs stay sane.
        assert_eq!(switch_wrap_layout(3, 23, 30), (3, 69, 46));
        assert_eq!(switch_wrap_layout(0, 23, 30), (3, 23, 0));
        assert_eq!(switch_wrap_layout(2, 0, 30), (15, 0, 0));
    }

    #[test]
    fn segmented_and_autohide_layout() {
        // Scroll bars at default (needs = ink + 8):
        // the old row ended at 536 in cw=520; slack
        // shrinks so it ends at 520, labels whole,
        // start unchanged.
        let g = segmented_layout(520, 200, 68, &[90, 100, 130],
                                 &[53, 78, 103], 8, 12);
        assert_eq!(g.start_off, 200);
        assert_eq!(g.end_off, 520);
        assert_eq!(g.rows, 1);
        assert!(g.min_slack >= 0);
        // Direction at font_size 17: Traditional
        // need 126 > default 110, row still fits.
        let g = segmented_layout(520, 200, 140, &[110, 110],
                                 &[90, 126], 8, 12);
        assert_eq!(g.cells[1].2, 126);
        assert!(g.end_off <= 520 && g.rows == 1);
        // Scroll bars at 17: needs alone overflow
        // from +200, so the row stacks (label row,
        // buttons at the content edge); every label
        // fits whole inside the column.
        let g = segmented_layout(520, 200, 105, &[90, 100, 130],
                                 &[84, 116, 150], 8, 12);
        assert_eq!(g.start_off, 0);
        assert_eq!(g.rows, 2);
        assert!(g.end_off <= 520 && g.min_slack >= 0);
        assert!(g.cells.iter().all(|c| c.1 == 1));
        // Narrow cw=360 at 17: stacked buttons wrap,
        // still inside the column, labels whole.
        let g = segmented_layout(360, 200, 105, &[90, 100, 130],
                                 &[84, 116, 150], 8, 12);
        assert!(g.rows >= 3 && g.end_off <= 360);
        assert!(g.min_slack >= 0);
        // Auto-hide default: exact old geometry.
        assert_eq!(autohide_layout(520, 96, 42, 4, 8, 12),
                   (300, 338, 60, 406, 436));
        // font_size 17 value ink 66: box widens to
        // 74, + shifts right, value fits whole.
        let (start, voff, vmax, plus, end) =
            autohide_layout(520, 150, 66, 4, 8, 12);
        assert_eq!((start, voff, vmax, plus, end),
                   (300, 338, 74, 420, 450));
        assert!(vmax >= 66);
        // Narrow cw=360: stepper shifts left inside.
        let (start, _, vmax, _, end) =
            autohide_layout(360, 150, 66, 4, 8, 12);
        assert!(end <= 360 && start >= 150 + 12 && vmax >= 66);
    }



    #[test]
    fn settings_lines_bound_geometry() {
        // Default 800 wide, 232 sidebar, spacing
        // sm/lg/xl 8/16/24, label gap 12, canonical
        // labels at the default text size (switch 209,
        // slider 165, shortcut 159 + button need 96,
        // duration 109): sidebar bound 200, content
        // 520, switch +300, track +180, duration value
        // +150 — all unchanged. Only the shortcut rows
        // go single-column: 159 + 12 + 128 > 256, the
        // label already painted under its button.
        let g = settings_lines_geometry(520, 232, 8, 16, 24, 12,
            209, 165, 159, 96, 109, 285, 11.0, 1.35);
        assert_eq!(g.sidebar_max, 200.0);
        assert_eq!(g.content_max, 520.0);
        assert_eq!((g.switch_off, g.switch_label_max), (300, 288.0));
        assert_eq!((g.slider_track_off, g.slider_label_max), (180, 168.0));
        assert_eq!((g.shortcut_cols, g.shortcut_col_w), (1, 520));
        assert_eq!((g.shortcut_btn_w, g.shortcut_btn_off), (128, 392));
        assert_eq!(g.shortcut_label_max, 380.0);
        assert_eq!(g.shortcut_pitch, 30);
        assert_eq!((g.duration_value_off, g.duration_label_max, g.duration_value_max),
                   (150, 138.0, 110.0));
        assert_eq!(g.about_footer_max, 432.0);
        // font_size 17 canonical labels (switch 323,
        // slider 255, shortcut 250 + button need 156,
        // duration 168): neighbours yield, labels fit
        // whole, everything inside cw=520.
        let g = settings_lines_geometry(520, 232, 8, 16, 24, 12,
            323, 255, 250, 156, 168, 440, 17.0, 1.35);
        assert_eq!((g.switch_off, g.switch_label_max), (335, 323.0));
        assert!(g.switch_off + 44 <= 520);
        assert_eq!((g.slider_track_off, g.slider_label_max), (267, 255.0));
        assert_eq!((g.shortcut_cols, g.shortcut_btn_w, g.shortcut_btn_off), (1, 156, 364));
        assert_eq!(g.shortcut_label_max, 352.0);
        assert!(250.0 <= g.shortcut_label_max);
        assert_eq!(g.shortcut_pitch, 31);
        assert_eq!((g.duration_value_off, g.duration_label_max, g.duration_value_max),
                   (180, 168.0, 80.0));
        // Wide window: two shortcut columns return
        // when label + gap + button fit the cell.
        let g = settings_lines_geometry(1120, 232, 8, 16, 24, 12,
            323, 255, 250, 156, 168, 440, 17.0, 1.35);
        assert_eq!(g.shortcut_cols, 2);
        assert!(250.0 <= g.shortcut_label_max);
        // Narrow 640 at font_size 17: cw=360, bounds
        // cap inside, switch/slider yield as far as
        // the window allows then ellipsise.
        let g = settings_lines_geometry(360, 232, 8, 16, 24, 12,
            323, 255, 250, 156, 168, 440, 17.0, 1.35);
        assert_eq!(g.content_max, 360.0);
        assert_eq!(g.switch_off, 316);
        assert_eq!(g.slider_track_off, 160); // track >=110, label yields
        assert_eq!(g.shortcut_btn_off, 204);
        assert!(g.shortcut_label_max < 250.0);
        // font20 / 640 real paint column (352, not the
        // 362 the stale derivation claimed): the switch
        // ends exactly at the column edge, never past it.
        let g = settings_lines_geometry(352, 240, 8, 16, 24, 12,
            380, 300, 300, 180, 200, 520, 20.0, 1.35);
        assert_eq!(g.content_max, 352.0);
        assert!(g.switch_off + 44 <= 352, "switch_off={}", g.switch_off);
        // Degenerate 320 wide: no negative bounds.
        let g = settings_lines_geometry(40, 232, 8, 16, 24, 12,
            323, 255, 250, 156, 168, 440, 17.0, 1.35);
        assert_eq!(g.content_max, 40.0);
        assert!(g.sidebar_max >= 0.0 && g.switch_label_max >= 0.0
            && g.slider_label_max >= 0.0 && g.shortcut_label_max >= 0.0
            && g.duration_label_max >= 0.0 && g.duration_value_max >= 0.0
            && g.about_footer_max >= 0.0);
    }

    #[test]
    fn theme_editor_hex_parse() {
        assert_eq!(parse_hex_color("#0071E3").as_deref(), Some("#0071e3"));
        assert_eq!(parse_hex_color("0a84ff").as_deref(), Some("#0a84ff"));
        assert_eq!(parse_hex_color("#abc").as_deref(), Some("#aabbcc"));
        assert_eq!(parse_hex_color("#12"), None);
        assert_eq!(parse_hex_color("#gggggg"), None);
        assert_eq!(parse_hex_color(""), None);
        assert_eq!(parse_hex_color("#0071e3ff"), None);
    }

    #[test]
    fn theme_editor_preset_round_trip_byte_stable() {
        // Export -> parse -> re-export from the parsed
        // theme+metrics must be byte-identical, and every
        // shipped preset must validate.
        let theme = Theme::builtin("dark");
        let eff = markhor_theme::Metrics::default();
        let text = canonical_preset_text("Round Trip", &theme, &eff);
        let (parsed, metrics_map) = parse_preset(&text).expect("export parses");
        let mut merged = serde_json::to_value(markhor_theme::Metrics::default()).unwrap();
        if let (Some(dst), src) = (merged.as_object_mut(), &metrics_map) {
            for (k, v) in src { dst.insert(k.clone(), v.clone()); }
        }
        let eff2: markhor_theme::Metrics = serde_json::from_value(merged).unwrap();
        let text2 = canonical_preset_text("Round Trip", &parsed, &eff2);
        assert_eq!(text, text2);
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/themes");
        let mut count = 0;
        for e in std::fs::read_dir(&root).expect("assets/themes exists") {
            let path = e.unwrap().path();
            if path.extension().map(|x| x == "toml").unwrap_or(false) {
                let tx = std::fs::read_to_string(&path).unwrap();
                parse_preset(&tx).unwrap_or_else(|err| panic!("shipped preset {path:?} invalid: {err}"));
                count += 1;
            }
        }
        assert!(count >= 4, "expected >=4 shipped presets, got {count}");
    }

    #[test]
    fn theme_editor_preset_rejects_bad_input() {
        assert!(parse_preset("not [valid toml").is_err());
        assert!(parse_preset("mode = \"plaid\"").is_err());
        assert!(parse_preset("[colors]\naccent = \"blue\"").is_err());
        assert!(parse_preset("[metrics]\nno_such_token = 3").is_err());
        assert!(parse_preset("[metrics]\nfont_size = \"big\"").is_err());
        assert!(parse_preset("[colors]\nsurface_alpha = 2.0").is_err());
    }

    #[test]
    fn sidebar_glyphs_vendored_unique_and_tiles_varied() {
        // v0.0.152 (owner video review): General, Printers
        // & Scanners and Software Update mapped to Lucide
        // files that were never vendored, so their tiles
        // painted blank silently; Focus/Screen Saver and
        // Menu Bar/Date & Time shared glyphs; General/
        // Appearance/About shared one grey tile. Every
        // page glyph must exist on disk, be unique, and
        // the three formerly-grey tiles must differ.
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/glyphs");
        let mut seen = std::collections::HashSet::new();
        for (id, _, _) in PAGES {
            let g = page_glyph(id).unwrap_or_else(|| panic!("no glyph for page {id}"));
            let (provider, file) = g.split_once(':').unwrap();
            let path = root.join(provider).join(format!("{file}.svg"));
            assert!(path.exists(), "page {id} glyph {g} not vendored at {path:?}");
            assert!(seen.insert(g), "glyph {g} used by two pages");
        }
        let colour = |id: &str| PAGES.iter().find(|(p, _, _)| *p == id).unwrap().2;
        let trio = [colour("general"), colour("appearance"), colour("about")];
        assert!(trio[0] != trio[1] && trio[1] != trio[2] && trio[0] != trio[2], "{trio:?}");
    }


    #[test]
    fn content_viewport_clips_to_card_with_padding() {
        // v0.0.180 owner screenshot: scrolled rows
        // painted above the card / under the status
        // band; heading sat on the card edge.
        let m = markhor_theme::Metrics::default();
        let vp = content_viewport(1280, 720, 232, &m);
        assert_eq!(vp.card_y, m.grouped_card_top);
        // Heading (content y=18) rests card_padding
        // below the card top at scroll 0.
        assert_eq!(18 + vp.offset - vp.card_y, m.card_padding);
        // Card bottom above the 40 px status band.
        assert!(vp.card_y + vp.card_h <= 720 - 40);
        // Scroll range: content bottom ends
        // card_padding above the card bottom; a page
        // that fits does not scroll.
        let content_h = 2000;
        let max = content_scroll_max(720, &m, content_h);
        assert_eq!(content_h - max + vp.offset,
                   vp.card_y + vp.card_h - m.card_padding);
        assert_eq!(content_scroll_max(720, &m, 300), 0);
    }

    #[test]
    fn wallpaper_scroll_fix_keys_bands_and_source_bound() {
        // Dev fix: animated maximise froze Wallpaper
        // (full-res gallery re-decode per geometry
        // step) and PageDown did nothing anywhere.
        let m = markhor_theme::Metrics::default();
        let max = content_scroll_max(620, &m, 1803);
        assert!(max > 0);
        let page = content_viewport(0, 620, 0, &m).card_h - m.form_row_height;
        use markhor_appkit::Key;
        assert_eq!(content_key_scroll(&Key::PageDown, 0, max, 620, &m), Some(page));
        assert_eq!(content_key_scroll(&Key::PageDown, max - 1, max, 620, &m), Some(max));
        assert_eq!(content_key_scroll(&Key::PageUp, page, max, 620, &m), Some(0));
        assert_eq!(content_key_scroll(&Key::PageUp, 10, max, 620, &m), Some(0));
        assert_eq!(content_key_scroll(&Key::Home, max, max, 620, &m), Some(0));
        assert_eq!(content_key_scroll(&Key::End, 0, max, 620, &m), Some(max));
        assert_eq!(content_key_scroll(&Key::Char('x'), 0, max, 620, &m), None);
        // A page that fits stays put.
        assert_eq!(content_key_scroll(&Key::PageDown, 0, 0, 620, &m), Some(0));
        // Band culling: exact edges, no band = visible.
        assert!(band_visible(None, 5000, 100));
        assert!(band_visible(Some((100, 142)), 50, 100));
        assert!(!band_visible(Some((100, 142)), 142, 100));
        assert!(!band_visible(Some((100, 142)), 0, 100));
        assert!(band_visible(Some((100, 142)), 141, 100));
        // Source bound: long side capped, aspect kept,
        // small images never upscaled.
        assert_eq!(wp_source_size(2560, 1440), (768, 432));
        assert_eq!(wp_source_size(1440, 2560), (432, 768));
        assert_eq!(wp_source_size(640, 360), (640, 360));
        assert_eq!(wp_source_size(0, 0), (1, 1));
    }

    #[test]
    fn responsive_sidebar_v235() {
        // Narrow Settings: full sidebar while content
        // minimum fits, shrink 1:1 to the sidebar
        // minimum, then icon rail; preferred width
        // (incl. a user-dragged one) never rewritten.
        let m = markhor_theme::Metrics::default();
        // Default-font label need fits the preferred
        // 232: v0.0.235 geometry exact.
        let need = sidebar_label_need(&m, 150);
        assert!(need <= 232, "need={need}");
        assert_eq!(responsive_sidebar_w(800, 232, need, &m), (232, false));
        assert_eq!(responsive_sidebar_w(640, 232, need, &m), (232, false));
        assert_eq!(responsive_sidebar_w(600, 232, need, &m), (200, false));
        assert_eq!(responsive_sidebar_w(560, 232, need, &m), (160, false));
        assert_eq!(responsive_sidebar_w(480, 232, need, &m), (56, true));
        assert_eq!(responsive_sidebar_w(400, 232, need, &m), (56, true));
        // Dragged-wide sidebar shrinks the same way and
        // returns intact at full width.
        assert_eq!(responsive_sidebar_w(700, 340, need, &m), (300, false));
        assert_eq!(responsive_sidebar_w(800, 340, need, &m), (340, false));
        // Content column at the proof widths.
        for (w, eff, cw) in [(640, 232, 360), (560, 160, 352),
                             (480, 56, 376), (400, 56, 296)] {
            assert_eq!(responsive_sidebar_w(w, 232, need, &m).0, eff);
            assert_eq!(content_column(w, eff, &m).1, cw);
        }
        // v0.0.237 font17: longest label needs past
        // 232 — effective grows to the need at 800,
        // budget-caps at 640 (content minimum kept),
        // rail unchanged at 480; a stored narrow
        // preference is outgrown only while labels
        // need it, and the max-width token caps growth.
        let need17 = sidebar_label_need(&m, 200);
        assert!(need17 > 232, "need17={need17}");
        assert_eq!(responsive_sidebar_w(800, 232, need17, &m),
                   (need17, false));
        assert_eq!(responsive_sidebar_w(640, 232, need17, &m),
                   (240, false));
        assert_eq!(responsive_sidebar_w(480, 232, need17, &m),
                   (56, true));
        assert_eq!(responsive_sidebar_w(800, 160, need17, &m),
                   (need17, false));
        assert_eq!(responsive_sidebar_w(1200, 232, 999, &m),
                   (m.settings_sidebar_max_width, false));
    }

    #[test]
    fn spacing_scaffold_status_and_wheel_v227() {
        // Audit D: one first-row y + heading position
        // on every page (was 52/60/64), content column
        // card_padding inside the card (default exact:
        // sidebar 232 -> content x 256, cw 520 at 800).
        let m = markhor_theme::Metrics::default();
        assert_eq!((page_top(&m), heading_y(&m)), (64, 18));
        assert_eq!(content_column(800, 232, &m), (256, 520));
        let vp = content_viewport(800, 620, 232, &m);
        assert_eq!((vp.card_x, vp.card_w), (240, 552));
        assert_eq!(heading_y(&m) + vp.offset - vp.card_y,
                   m.card_padding);
        assert_eq!(vp.card_y + vp.card_h,
                   620 - m.status_band_height - m.spacing_sm);
        // Status: pkexec blank-line stderr collapses
        // to one logical line (paint ellipsises it).
        assert_eq!(
            collapse_status("pkexec failed: Not authorized\n\nThis incident has been reported"),
            "pkexec failed: Not authorized This incident has been reported");
        assert_eq!(collapse_status("  a \t b\r\nc "), "a b c");
        assert_eq!(collapse_status(""), "");
        // Wheel steps are pitch multiples (was +-60
        // vs form pitch 48: always mid-row sliced).
        assert_eq!(content_wheel_step(&m), 2 * m.form_row_height);
        assert_eq!(content_wheel_step(&m) % m.form_row_height, 0);
        assert_eq!(sidebar_wheel_step(&m),
                   2 * sidebar_row_pitch(&m));
        // Modal controls = Settings control height
        // (was literal 28 vs 24).
        let g = modal_geometry(800, 620, &m, true, true);
        assert_eq!(g.title.3, m.settings_control_height);
        assert_eq!(g.search.unwrap().3, m.settings_control_height);
        assert_eq!(g.path.unwrap().3, m.settings_control_height);
        assert_eq!(g.apply.3, m.settings_control_height);
        assert_eq!(g.cancel.3, m.settings_control_height);
    }

    #[test]
    fn sidebar_scrollbar_geometry_and_drag_math() {
        // 232x620 sidebar, 27 pages at 32 px pitch
        // (v0.0.153, was 30) under the 80 px header:
        // viewport 536, max offset 328, thumb h=332 at
        // the top, page = one viewport.
        assert!(sidebar_scrollbar(232, 620, 16, 0, &markhor_theme::Metrics::default()).is_none());
        assert!(sidebar_scrollbar(232, 620, 0, 0, &markhor_theme::Metrics::default()).is_none());
        let sb = sidebar_scrollbar(232, 620, 27, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (222, 80, 536));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off, sb.page), (80, 332, 328, 536));
        // Grab at thumb centre (grab=166): no jump, half
        // travel lands at half the offset, ends clamp.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(246, 166, 80, 536, 332, 328), 0);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(348, 166, 80, 536, 332, 328), 164);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 166, 80, 536, 332, 328), 328);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 166, 80, 536, 332, 328), 0);
        let end = sidebar_scrollbar(232, 620, 27, 328, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 80 + 536);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(end.thumb_y + 166, 166, 80, 536, end.thumb_h, 328), 328);
        // Track click pages one viewport, or jumps.
        assert_eq!(markhor_appkit::scrollbar_click_scroll(600, 80, 536, 0, 328, 536, false), 328);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(100, 80, 536, 164, 328, 536, false), 0);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(348, 80, 536, 0, 328, 536, true), 164);
    }

    #[test]
    fn notif_scrollbar_geometry_and_drag_math() {
        // 800x620 window, content x=256 cw=520: 9 visible
        // rows at two-line pitch 46 from y=116, track
        // h=410. 20 seen apps: max offset 11, thumb
        // h=184 at the top in the gutter right
        // of the switches.
        assert_eq!(notif_visible_rows(620, &markhor_theme::Metrics::default()), 9);
        assert_eq!(notif_visible_rows(760, &markhor_theme::Metrics::default()), 9);
        assert_eq!(notif_visible_rows(500, &markhor_theme::Metrics::default()), 7);
        assert!(notif_scrollbar(256, 520, 620, 9, 0, &markhor_theme::Metrics::default()).is_none());
        assert!(notif_scrollbar(256, 520, 620, 0, 0, &markhor_theme::Metrics::default()).is_none());
        let sb = notif_scrollbar(256, 520, 620, 20, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (766, 116, 410));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off, sb.page), (116, 184, 11, 9));
        // Grab at thumb centre (grab=91): no jump, dragging
        // the centre 207->320 lands at offset 6, ends clamp.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(208, 92, 116, 410, 184, 11), 0);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(321, 92, 116, 410, 184, 11), 6);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 92, 116, 410, 184, 11), 11);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 92, 116, 410, 184, 11), 0);
        let end = notif_scrollbar(256, 520, 620, 20, 11, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 116 + 410);
        // Track click pages one viewport, or jumps.
        assert_eq!(markhor_appkit::scrollbar_click_scroll(482, 116, 410, 6, 11, 9, false), 11);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(130, 116, 410, 11, 11, 9, false), 2);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(130, 116, 410, 2, 11, 9, true), 0);
        // Shorter window: fewer rows, larger max offset.
        assert_eq!(notif_max_off(500, 20, &markhor_theme::Metrics::default()), 13);
    }

    fn modal_test_options() -> Vec<ModalOption> {
        ["Inter", "DejaVu Sans", "Liberation Serif", "Noto Sans"]
            .iter().map(|n| ModalOption {
                value: n.to_string(), label: n.to_string(),
                detail: String::new(), icon: String::new(),
            }).collect()
    }

    #[test]
    fn modal_filter_and_selection_clamp() {
        let options = modal_test_options();
        assert_eq!(modal_filter_indices(&options, ""), vec![0, 1, 2, 3]);
        assert_eq!(modal_filter_indices(&options, "sans"), vec![1, 3]);
        assert_eq!(modal_filter_indices(&options, "  SANS "), vec![1, 3]);
        assert_eq!(modal_filter_indices(&options, "zzz"), Vec::<usize>::new());
        // Clamp: inside, past the end, empty list.
        assert_eq!(modal_clamp_sel(2, 4), 2);
        assert_eq!(modal_clamp_sel(9, 4), 3);
        assert_eq!(modal_clamp_sel(0, 0), 0);
        // Move: steps and both-end clamps, no wrap.
        assert_eq!(modal_move(1, 1, 4), 2);
        assert_eq!(modal_move(3, 1, 4), 3);
        assert_eq!(modal_move(0, -1, 4), 0);
        assert_eq!(modal_move(0, 1, 0), 0);
        // Scroll keeps the highlight visible.
        assert_eq!(modal_scroll_for(0, 0, 3, 10), 0);
        assert_eq!(modal_scroll_for(5, 0, 3, 10), 3);
        assert_eq!(modal_scroll_for(2, 5, 3, 10), 2);
        assert_eq!(modal_scroll_for(9, 0, 3, 10), 7);
        assert_eq!(modal_scroll_for(1, 9, 3, 2), 0);
        // Search field only for long lists.
        assert!(!modal_has_search(10));
        assert!(modal_has_search(11));
    }

    #[test]
    fn modal_cancel_never_writes() {
        // Cancel/Esc/click-outside: never a write,
        // whatever was highlighted while previewing.
        assert_eq!(modal_outcome(false, Some("Dark"), "light"), None);
        assert_eq!(modal_outcome(false, Some("light"), "light"), None);
        assert_eq!(modal_outcome(false, None, "light"), None);
        // Apply with no highlight (empty filter): none.
        assert_eq!(modal_outcome(true, None, "light"), None);
        // Re-applying the current value: no rewrite,
        // so the file stays byte-exact.
        assert_eq!(modal_outcome(true, Some("light"), "light"), None);
        // Apply a different value: exactly that write.
        assert_eq!(modal_outcome(true, Some("dark"), "light").as_deref(),
                   Some("dark"));
        // Apply routes through the existing dispatch
        // actions (same writers/formats as before).
        assert_eq!(modal_dispatch_action(&ModalKind::FontFamily, "Inter"),
                   "fontfamily:set:Inter");
        assert_eq!(modal_dispatch_action(&ModalKind::IconTheme, "Papirus"),
                   "icontheme:Papirus");
        assert_eq!(modal_dispatch_action(&ModalKind::IconTheme, "WhiteSur"),
                   "icontheme:WhiteSur");
        assert_eq!(modal_dispatch_action(&ModalKind::ThemeMode, "dark"),
                   "mode:dark");
        assert_eq!(modal_dispatch_action(&ModalKind::ColourMode, "dark"),
                   "mode:dark");
        assert_eq!(modal_dispatch_action(&ModalKind::CursorTheme, "WhiteSur"),
                   "cursortheme:WhiteSur");
        assert_eq!(modal_dispatch_action(
            &ModalKind::DefaultApp("browser".into()), "firefox"),
            "defapp-set:browser:firefox");
        assert_eq!(modal_dispatch_action(&ModalKind::MinimiseEffect, "genie"),
                   "dockminfx:set:genie");
        assert_eq!(modal_dispatch_action(
            &ModalKind::HotEdge("tl".into()), "launchpad"),
            "corner-set:tl:launchpad");
        assert_eq!(modal_dispatch_action(&ModalKind::PerformanceMode, "reduced"),
                   "perf-mode:reduced");
    }

    #[test]
    fn modal_geometry_balanced_padding() {
        let m = markhor_theme::Metrics::default();
        let g = modal_geometry(800, 620, &m, true, true);
        // Card centred, inside the window.
        assert_eq!(g.card.0, (800 - g.card.2) / 2);
        assert_eq!(g.card.1, (620 - g.card.3) / 2);
        assert!(g.card.2 <= 660 && g.card.3 <= 540);
        // Balanced padding: title/list/preview/path/
        // buttons all inset card_padding from the
        // card edges, regions split by spacing_sm.
        assert_eq!(g.title.0 - g.card.0, m.card_padding);
        assert_eq!(g.list.0 - g.card.0, m.card_padding);
        assert_eq!(g.card.0 + g.card.2 - (g.preview.0 + g.preview.2),
                   m.card_padding);
        assert_eq!(g.preview.0 - (g.list.0 + g.list.2), m.spacing_sm);
        assert_eq!(g.card.1 + g.card.3 - (g.apply.1 + g.apply.3),
                   m.card_padding);
        assert_eq!(g.apply.0 - (g.cancel.0 + g.cancel.2), m.spacing_sm);
        assert!(g.search.is_some() && g.path.is_some());
        assert!(g.visible >= 5);
        // No search/path: body grows, no phantom rows.
        let g2 = modal_geometry(800, 620, &m, false, false);
        assert!(g2.search.is_none() && g2.path.is_none());
        assert!(g2.list.3 > g.list.3);
        // Narrow window: card still inside, rects sane.
        let g3 = modal_geometry(480, 420, &m, true, true);
        assert!(g3.card.0 >= 0 && g3.card.0 + g3.card.2 <= 480);
        assert!(g3.card.1 >= 0 && g3.card.1 + g3.card.3 <= 420);
        assert!(g3.list.2 > 0 && g3.preview.2 > 0 && g3.visible >= 1);
        // v0.0.245: default hint stays inline.
        assert!(!g.hint_stacked);
        // Large text: card keeps the spacing_xl
        // margin inside the window, the hint stacks
        // in full above Cancel/Apply, and the footer
        // stays inside the card padding at 480/640.
        let mut big = markhor_theme::Metrics::default();
        big.font_size = 20.0;
        markhor_theme::derive_text_roles(&mut big, &[]);
        for w in [480, 640] {
            let gb = modal_geometry(w, 571, &big, true, false);
            assert!(gb.hint_stacked, "w={}", w);
            assert_eq!(gb.card.1, big.spacing_sm);
            assert_eq!(571 - (gb.card.1 + gb.card.3),
                       big.spacing_xl);
            assert_eq!(gb.card.1 + gb.card.3
                       - (gb.apply.1 + gb.apply.3),
                       big.card_padding);
            assert!(gb.hint.1 + gb.hint.3 <= gb.apply.1);
            assert_eq!(gb.hint.2,
                       gb.card.2 - 2 * big.card_padding);
            assert!(gb.list.3 > 0 && gb.preview.2 >= 274);
        }
    }

    #[test]
    fn modal_xcursor_parse_picks_size_and_premultiplies() {
        // Synthetic Xcursor: header + 2 TOC entries
        // (24px and 48px images), 2x1 pixels each.
        let mut bytes: Vec<u8> = Vec::new();
        let push = |b: &mut Vec<u8>, v: u32| b.extend_from_slice(&v.to_le_bytes());
        push(&mut bytes, 0x7275_6358); // Xcur
        push(&mut bytes, 16);
        push(&mut bytes, 0x0001_0000);
        push(&mut bytes, 2);
        let toc_at = bytes.len();
        push(&mut bytes, 0xfffd_0002); push(&mut bytes, 24); push(&mut bytes, 0);
        push(&mut bytes, 0xfffd_0002); push(&mut bytes, 48); push(&mut bytes, 0);
        let img = |b: &mut Vec<u8>, size: u32, px: [u32; 2]| {
            let pos = b.len() as u32;
            push(b, 36); push(b, 0xfffd_0002); push(b, size);
            push(b, 1); push(b, 2); push(b, 1);
            push(b, 0); push(b, 0); push(b, 0);
            push(b, px[0]); push(b, px[1]);
            pos
        };
        let p24 = img(&mut bytes, 24, [0xffff_0000, 0x8000_ff00]);
        let p48 = img(&mut bytes, 48, [0xff00_00ff, 0x0000_0000]);
        bytes[toc_at + 8..toc_at + 12].copy_from_slice(&p24.to_le_bytes());
        bytes[toc_at + 20..toc_at + 24].copy_from_slice(&p48.to_le_bytes());
        // want 24 -> the 24 chunk; want 32 -> 48
        // (smallest >= want); want 96 -> largest (48).
        let (w, h, px) = parse_xcursor(&bytes, 24).expect("24 chunk");
        assert_eq!((w, h), (2, 1));
        assert_eq!(&px[0..4], &0xffff_0000u32.to_le_bytes());
        // Half-alpha green premultiplies to 0x80.
        assert_eq!(&px[4..8], &0x8000_8000u32.to_le_bytes());
        let (_, _, px) = parse_xcursor(&bytes, 32).expect("48 chunk");
        assert_eq!(&px[0..4], &0xff00_00ffu32.to_le_bytes());
        assert!(parse_xcursor(&bytes, 96).is_some());
        // Malformed input -> None (specimen fallback).
        assert!(parse_xcursor(b"not a cursor", 24).is_none());
        assert!(parse_xcursor(&bytes[..20], 24).is_none());
    }
    #[test]
    fn host_xkb_lst_parser() {
        let text = "! model\n  pc105  Generic\n! layout\n  us  English (US)\n  de  German\n! variant\n  nodeadkeys  de: German (no dead keys)\n  intl  us: English (intl.)\n";
        let (layouts, variants) = parse_xkb_lst(text);
        assert_eq!(layouts, vec![("us".into(), "English (US)".into()),
                                 ("de".into(), "German".into())]);
        assert_eq!(variants.len(), 2);
        assert_eq!(variants[0], ("nodeadkeys".into(), "de".into(),
                                 "German (no dead keys)".into()));
        assert!(parse_xkb_lst("").0.is_empty());
    }

    #[test]
    fn host_passwd_parser() {
        let text = "root:x:0:0:root:/root:/bin/bash\nalex:x:1000:1000:Alex Rivers,,,:/home/alex:/bin/bash\nnobody:x:65534:65534:nobody:/nonexistent:/usr/sbin/nologin\nbad line\n";
        let users = parse_passwd(text);
        assert_eq!(users.len(), 3);
        assert_eq!(users[1].name, "alex");
        assert_eq!(users[1].uid, 1000);
        assert_eq!(users[1].gecos, "Alex Rivers");
        let regular: Vec<_> = users.iter()
            .filter(|u| u.uid >= 1000 && u.uid < 60000).collect();
        assert_eq!(regular.len(), 1);
    }

    #[test]
    fn host_lsblk_json_parser() {
        let text = r#"{"blockdevices":[
          {"name":"sda","size":"100G","type":"disk","fstype":null,"mountpoint":null,"fsuse%":null,
           "children":[
             {"name":"sda1","size":"1G","type":"part","fstype":"vfat","mountpoint":"/boot/efi","fsuse%":"12%"},
             {"name":"sda2","size":"99G","type":"part","fstype":"ext4","mountpoints":["/"],"fsuse%":"42%"}
           ]},
          {"name":"sdb1","size":"8G","type":"part","fstype":"vfat","mountpoint":null,"fsuse%":null}
        ]}"#;
        let rows = parse_lsblk_json(text);
        assert_eq!(rows.len(), 4);
        assert_eq!((rows[0].name.as_str(), rows[0].depth), ("sda", 0));
        assert_eq!((rows[2].name.as_str(), rows[2].mount.as_str(),
                    rows[2].used_pct), ("sda2", "/", Some(42)));
        assert_eq!(rows[3].mount, "");
        assert!(parse_lsblk_json("not json").is_empty());
        assert!(parse_lsblk_json("{}").is_empty());
    }

    #[test]
    fn host_zones_and_locales_parsers() {
        let zones = parse_zones("Europe/London\nAsia/Karachi\nUTC\nBad Zone\nAsia/Karachi\n");
        assert_eq!(zones, vec!["Asia/Karachi", "Europe/London", "UTC"]);
        let locales = parse_locales("C\nC.UTF-8\nPOSIX\nen_US.utf8\nur_PK.utf8\n");
        assert_eq!(locales, vec!["en_US.utf8", "ur_PK.utf8"]);
    }

    #[test]
    fn host_printer_profile_xinput_parsers() {
        assert_eq!(parse_lpstat("printer HP_Laser is idle.  enabled since x\nprinter PDF disabled\n"),
                   vec!["HP_Laser", "PDF"]);
        let (profiles, cur) = parse_power_profiles(
            "  performance:\n    Driver: x\n* balanced:\n    Driver: y\n  power-saver:\n");
        assert_eq!(profiles, vec!["performance", "balanced", "power-saver"]);
        assert_eq!(cur, "balanced");
        let ptrs = parse_xinput_pointers(
            "⎡ Virtual core pointer  id=2  [master pointer]\n⎜   ↳ Logitech Mouse  id=10  [slave  pointer]\n⎣ Virtual core keyboard  id=3  [master keyboard]\n");
        assert_eq!(ptrs.len(), 2);
        assert_eq!(ptrs[1].0, "10");
    }


    #[test]
    fn v228_friendly_names() {
        // Storage: model/label/partition primaries,
        // decimal sizes, friendly fstype.
        let disk = DiskRow {
            name: "nvme0n1".into(), size: String::new(),
            size_bytes: 500_107_862_016, typ: "disk".into(),
            fstype: String::new(), mount: String::new(),
            used_pct: None, depth: 0,
            model: "Samsung SSD 970".into(), label: String::new(),
            partlabel: String::new(), tran: "nvme".into(),
            ..Default::default()
        };
        assert_eq!(disk_friendly_label(&disk),
                   "Samsung SSD 970 — 500 GB · NVMe");
        let part = DiskRow {
            name: "sda1".into(), size: String::new(),
            size_bytes: 465_000_000_000, typ: "part".into(),
            fstype: "ext4".into(), mount: "/".into(),
            used_pct: Some(62), depth: 1, model: String::new(),
            label: String::new(), partlabel: String::new(),
            tran: String::new(), ..Default::default()
        };
        assert_eq!(disk_friendly_label(&part),
            "Partition 1 — 465 GB · ext4 (Linux) · mounted at / (62% used)");
        assert_eq!(partition_number("nvme0n1p2"), Some(2));
        assert_eq!(partition_number("mmcblk0p1"), Some(1));
        assert_eq!(fmt_bytes(500_000_000_000), "500 GB");
        // Keyboard layout/variant from evdev tables.
        let layouts = vec![("us".to_string(), "English (US)".to_string()),
                           ("de".to_string(), "German".to_string())];
        assert_eq!(layout_friendly_in(&layouts, "us"), "English (US)");
        let variants = vec![("nodeadkeys".to_string(), "de".to_string(),
                             "German (no dead keys)".to_string())];
        assert_eq!(variant_friendly_in(&variants, "de", "nodeadkeys"),
                   "German (no dead keys)");
        assert_eq!(variant_friendly_in(&variants, "de", ""), "Default");
        // Printers: description primary.
        let long = parse_lpstat_long(
            "printer HP_LaserJet_Pro is idle.\n\
             \tDescription: HP LaserJet Pro\n\tLocation: Office\n");
        assert_eq!(long.len(), 1);
        assert_eq!(printer_friendly(&long[0].0, &long[0].1),
                   "HP LaserJet Pro");
        assert_eq!(printer_friendly("HP_LaserJet_Pro", ""),
                   "HP LaserJet Pro");
        // Users: full name + role primary.
        let admins = parse_admin_users(
            "sudo:x:27:ubuntu,alex\nusers:x:100:\n");
        assert_eq!(admins, vec!["ubuntu", "alex"]);
        let u = UserRow { name: "ubuntu".into(), uid: 1000,
            gecos: "Ubuntu User".into(), home: "/home/ubuntu".into(),
            shell: "/bin/bash".into() };
        assert_eq!(user_friendly_label(&u, &admins, "ubuntu"),
                   "Ubuntu User — Administrator · ubuntu · you");
    }

    #[test]
    fn v228_about_parsers() {
        assert_eq!(parse_os_release(
            "NAME=\"Ubuntu\"\nPRETTY_NAME=\"Ubuntu 24.04.5 LTS\"\n"),
            "Ubuntu 24.04.5 LTS");
        let cpu = "processor\t: 0\nmodel name\t: Intel(R) Core(TM) \
                   i7-8565U CPU @ 1.80GHz\nphysical id\t: 0\n\
                   core id\t: 0\nprocessor\t: 1\nmodel name\t: \
                   Intel(R) Core(TM) i7-8565U CPU @ 1.80GHz\n\
                   physical id\t: 0\ncore id\t: 1\n";
        let (model, logical, physical) = parse_cpuinfo(cpu);
        assert_eq!(model, "Intel Core i7-8565U @ 1.80GHz");
        assert_eq!((logical, physical), (2, 2));
        let (total, avail) = parse_meminfo(
            "MemTotal:       16384000 kB\nMemAvailable:    8192000 kB\n");
        assert_eq!(total, 16384000 * 1024);
        assert_eq!(avail, 8192000 * 1024);
        assert_eq!(dmi_clean("To be filled by O.E.M."), None);
        assert_eq!(dmi_clean("None"), None);
        assert_eq!(dmi_clean("ThinkPad X1").unwrap(), "ThinkPad X1");
        assert_eq!(parse_lspci_gpu(
            "00:02.0 VGA compatible controller [0300]: Intel \
             Corporation UHD Graphics [8086:9a49] (rev 01)\n").unwrap(),
            "Intel Corporation UHD Graphics");
        assert!(parse_lspci_gpu(
            "00:01.0 VGA compatible controller [0300]: Device [1234:1111] (rev 02)\n").is_none());
        assert_eq!(parse_df(
            "Filesystem 1B-blocks Used Available Use% Mounted on\n\
             /dev/sda1 500000000000 310000000000 190000000000 62% /\n"),
            Some((500000000000, 310000000000, 190000000000)));
        assert_eq!(fmt_uptime(2 * 86400 + 3 * 3600 + 20 * 60),
                   "2 days, 3 h 20 min");
        // xrandr rates + EDID name.
        let (name, modes, cur, hz) = parse_xrandr(
            "Screen 0: minimum 8 x 8\nVirtual-1 connected primary \
             1920x1080+0+0 0mm x 0mm\n   1920x1080     60.00*+  \
             59.94\n   1280x720      60.00\nHDMI-1 disconnected\n");
        assert_eq!(name, "Virtual-1");
        assert_eq!(cur, "1920x1080");
        assert_eq!(hz, Some(60.0));
        assert_eq!(modes.len(), 2);
        let mut edid = vec![0u8; 128];
        edid[54 + 3] = 0xFC;
        edid[54 + 5..54 + 5 + 8].copy_from_slice(b"DELL U27");
        edid[54 + 5 + 8] = 0x0A;
        assert_eq!(parse_edid_name(&edid).unwrap(), "DELL U27");
        assert!(parse_edid_name(&[0u8; 16]).is_none());
    }

    #[test]
    fn host_dock_defaults_match_painter() {
        // First-click bug: painter true, dispatch false.
        assert!(dock_default("show_running"));
        assert!(dock_default("show_recents"));
        assert!(!dock_default("magnification"));
        assert!(!dock_default("autohide"));
        // v0.0.246: overlay default — no reserved band.
        assert!(!dock_default("reserve_space"));
    }

    #[test]
    fn host_search_keywords_find_controls() {
        assert!(page_matches("network", "Network", "wifi"));
        assert!(page_matches("sound", "Sound", "volume"));
        assert!(page_matches("date-time", "Date & Time", "timezone"));
        assert!(page_matches("storage", "Storage", "format"));
        assert!(page_matches("storage", "Storage", "trash"));
        assert!(page_matches("keyboard", "Keyboard", "layout"));
        assert!(page_matches("users", "Users", "password"));
        assert!(!page_matches("sound", "Sound", "wifi"));
        // Desktop widgets live on Desktop & Dock; searching
        // the feature or any card name must find that page.
        for q in ["widgets", "widget", "clock", "calendar",
                  "weather", "reminders", "up next", "disable"] {
            assert!(page_matches("desktop-dock", "Desktop & Dock", q), "{q}");
        }
    }

    #[test]
    fn host_modal_dispatch_actions() {
        assert_eq!(modal_dispatch_action(&ModalKind::KeyboardLayout, "de"),
                   "host:kb-layout:de");
        assert_eq!(modal_dispatch_action(
            &ModalKind::DisplayMode("HDMI-1".into()), "1920x1080@60"),
                   "host:disp-mode:HDMI-1:1920x1080@60");
        assert_eq!(modal_dispatch_action(
            &ModalKind::FormatFs("/dev/sdb1".into()), "ext4"),
            "host:format:/dev/sdb1:ext4");
        assert_eq!(fmt_bytes(1536), "1.5 KB");
    }

    #[test]
    fn v231_host_snap_parsers() {
        // All outputs, Hz, primary, rotation, position.
        let text = "Screen 0: minimum 8 x 8, current 3840 x 1080\n\
            eDP-1 connected primary 1920x1080+0+0 (normal left inverted right x axis y axis) 344mm x 194mm\n\
            \x20  1920x1080     60.02*+  59.94\n\
            \x20  1280x720      60.00\n\
            HDMI-1 connected 1080x1920+1920+0 left (normal left inverted right x axis y axis) 527mm x 296mm\n\
            \x20  1920x1080    144.00*  60.00\n\
            DP-1 disconnected (normal left inverted right x axis y axis)\n";
        let outs = parse_xrandr_outputs(text);
        assert_eq!(outs.len(), 3);
        assert!(outs[0].primary && outs[0].connected);
        assert_eq!(outs[0].current, "1920x1080");
        assert_eq!(outs[0].current_hz, Some(60.02));
        assert_eq!(outs[0].modes[0].1.len(), 2);
        assert_eq!(outs[1].rotation, "left");
        assert_eq!(outs[1].pos, (1920, 0));
        assert_eq!(outs[1].current_hz, Some(144.0));
        assert!(!outs[2].connected);
        // SMART via udisks + smartctl, honest None.
        let smart = parse_udisks_smart(
            "  SmartFailing:                    false\n  SmartTemperature:                313\n  SmartPowerOnSeconds:             360000\n  SmartNumAttributesFailing:       0\n");
        assert_eq!(smart.as_deref(),
            Some("SMART health: Verified · 40 °C · powered on 100 h"));
        assert!(parse_udisks_smart("  Id: WDC").is_none());
        assert_eq!(parse_smartctl_health(
            "SMART overall-health self-assessment test result: PASSED")
            .as_deref(), Some("SMART health: Verified"));
        assert!(parse_smartctl_health("no smart here").is_none());
        // Usage categories clamp to used.
        assert_eq!(usage_categories(100, 30, 40, 50), (30, 40, 30, 0));
        assert_eq!(usage_categories(100, 10, 20, 30), (10, 20, 30, 40));
        // Mount options.
        let mounts = parse_proc_mounts(
            "/dev/sda2 / ext4 rw,relatime 0 0\ntmpfs /run tmpfs rw,nosuid 0 0\n");
        assert_eq!(mounts["/"].2, "rw,relatime");
        // Label/fsck/grow argv + validation.
        let all = |_: &str| true;
        let none = |_: &str| false;
        assert_eq!(label_tool_argv("ext4", "/dev/sda2", "Data", &all)
            .unwrap(), vec!["e2label", "/dev/sda2", "Data"]);
        assert!(label_tool_argv("ext4", "/dev/sda2", "Data", &none)
            .is_none());
        assert!(label_tool_argv("crypto_LUKS", "/dev/sda2", "X", &all)
            .is_none());
        assert_eq!(fsck_argv("ext4", "/dev/sda2", &all).unwrap(),
            vec!["e2fsck", "-n", "/dev/sda2"]);
        assert_eq!(grow_argv("btrfs", "/dev/sda2", "/").unwrap(),
            vec!["btrfs", "filesystem", "resize", "max", "/"]);
        assert!(grow_argv("xfs", "/dev/sda2", "").is_none());
        assert!(valid_volume_label("ext4", "My Data"));
        assert!(!valid_volume_label("vfat", "THISLABELISTOOLONG"));
        assert!(!valid_volume_label("ext4", "a/b"));
        assert!(!valid_volume_label("ext4", ""));
        // Modal dispatch for new pickers.
        assert_eq!(modal_dispatch_action(&ModalKind::SoundSource, "mic"),
                   "host:source:mic");
        assert_eq!(modal_dispatch_action(
            &ModalKind::SoundPort(true), "analog-output-headphones"),
            "host:sink-port:analog-output-headphones");
        assert_eq!(modal_dispatch_action(
            &ModalKind::DisplayArrange("HDMI-1".into()), "mirror"),
            "host:disp-arrange:HDMI-1:mirror");
        assert!(host_snap_page("storage") && host_snap_page("sound"));
        assert!(host_snap_page("network") && host_snap_page("users"));
        assert!(!host_snap_page("focus"));
    }

    #[test]
    fn v011_short_cpu() {
        assert_eq!(short_cpu_model("AMD EPYC 7551 32-Core Processor"), "AMD EPYC 7551 32-Core");
        assert_eq!(short_cpu_model("Intel(R) Core(TM) i7-8565U CPU"), "Intel Core i7-8565U");
    }

    #[test]
    fn v232_wave2_parsers() {
        let all = "Home\\:WiFi:uuid-1:802-11-wireless:wlan0\nOffice VPN:uuid-2:vpn:\nWired:uuid-3:802-3-ethernet:eth0\n";
        let act = "Home\\:WiFi:uuid-1:802-11-wireless:wlan0\n";
        let conns = parse_nmcli_conns(all, act);
        assert_eq!(conns.len(), 3);
        assert_eq!(conns[0].name, "Home:WiFi");
        assert!(conns[0].active && !conns[1].active);
        assert!(is_vpn_kind(&conns[1].kind));
        assert_eq!(conn_kind_friendly("wireguard"), "WireGuard VPN");
        let addrs = parse_ip_brief("lo UNKNOWN 127.0.0.1/8 ::1/128\neth0 UP 192.168.1.20/24 fe80::1/64 2001:db8::5/64\n");
        assert_eq!(addrs["eth0"].0, "192.168.1.20");
        assert_eq!(addrs["eth0"].1, "2001:db8::5");
        assert_eq!(parse_default_route("default via 192.168.1.1 dev eth0 proto dhcp metric 100\n"),
            Some(("192.168.1.1".into(), "eth0".into())));
        assert_eq!(parse_resolv_conf("# c\nnameserver 1.1.1.1\nnameserver 8.8.8.8\n"),
            vec!["1.1.1.1", "8.8.8.8"]);
        let jobs = parse_lpstat_jobs("Office-42 alex 2048 Wed 17 Dec 2026\nPDF-7 root 512 Wed 17 Dec 2026\n");
        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].printer, "Office");
        assert_eq!(parse_scanimage("device `genesys:libusb:001:002' is a Canon LiDE flatbed scanner\n"),
            vec!["Canon LiDE flatbed scanner"]);
        let (nat, tap, spd) = parse_xinput_props("\tlibinput Natural Scrolling Enabled (285):\t1\n\tlibinput Natural Scrolling Enabled Default (286):\t0\n\tlibinput Tapping Enabled (300):\t0\n\tlibinput Accel Speed (290):\t0.250000\n");
        assert_eq!(nat, Some(true));
        assert_eq!(tap, Some(false));
        assert_eq!(spd, Some(0.25));
        let (click, scroll, toggles) = parse_trackpad_props(
            "\tlibinput Click Method Enabled (310):\t0, 1\n\tlibinput Click Method Enabled Default (311):\t1, 0\n\tlibinput Scroll Method Enabled (312):\t0, 1, 0\n\tlibinput Tapping Drag Enabled (313):\t1\n\tlibinput Left Handed Enabled (314):\t0\n");
        assert_eq!(click.as_deref(), Some("clickfinger"));
        assert_eq!(scroll.as_deref(), Some("edge"));
        assert_eq!(toggles.get("tap_drag"), Some(&true));
        assert_eq!(toggles.get("left_handed"), Some(&false));
        let (user, guest) = parse_lightdm("[Seat:*]\nautologin-user=old\nallow-guest=true\nautologin-user=alex\nallow-guest=false\n");
        assert_eq!(user, "alex");
        assert_eq!(guest, Some(false));
        assert_eq!(weekday_mon0(2026, 12, 17), 3);
        assert_eq!(weekday_mon0(1970, 1, 1), 3);
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(dt_arg(2026, 12, 17, 9, 5), "2026-12-17 09:05:00");
        assert!(valid_full_name("Alex Rivers"));
        assert!(!valid_full_name("Bad:Name"));
        assert!(!valid_full_name(""));
        assert!(valid_queue_name("Office-1"));
        assert!(!valid_queue_name("bad name"));
        assert_eq!(modal_dispatch_action(&ModalKind::UserType("bob".into()), "admin"),
            "host:user-type:bob:admin");
        assert_eq!(modal_dispatch_action(&ModalKind::ProxyMode, "manual"),
            "host:proxy-mode:manual");
        assert_eq!(modal_dispatch_action(&ModalKind::CapsRemap, "escape"),
            "host:caps-remap:escape");
        assert!(host_snap_page("printers") && host_snap_page("date-time")
            && host_snap_page("mouse"));
    }


    #[test]
    fn audit_2026_12_20_gh_guards() {
        // LUKS/LVM root container, EFI, fstab home, USB.
        let json = r#"{"blockdevices":[
          {"name":"sda","type":"disk","pttype":"gpt","children":[
            {"name":"sda1","type":"part","fstype":"vfat",
             "parttype":"c12a7328-f81f-11d2-ba4b-00a0c93ec93b"},
            {"name":"sda2","type":"part","fstype":"crypto_LUKS","children":[
              {"name":"dm-0","type":"crypt","children":[
                {"name":"dm-1","type":"lvm","mountpoints":["/"]}]}]},
            {"name":"sda3","type":"part","fstype":"ext4","uuid":"HOME-UUID"},
            {"name":"sda4","type":"part","fstype":"swap","mountpoints":["[SWAP]"]}
          ]},
          {"name":"sdb","type":"disk","rm":true,"hotplug":true,"children":[
            {"name":"sdb1","type":"part","fstype":"vfat","rm":true},
            {"name":"sdb2","type":"part","fstype":"ext4","rm":true,
             "mountpoints":["/media/alex/USB"]}
          ]}
        ]}"#;
        let mut disks = parse_lsblk_json(json);
        annotate_disk_protection(&mut disks,
            "UUID=HOME-UUID /home ext4 defaults 0 2\n", "Filename Type\n");
        let row = |n: &str| disks.iter().find(|d| d.name == n).unwrap().clone();
        assert!(format_refusal(&disks, &row("sda1")).is_some(), "EFI");
        assert!(format_refusal(&disks, &row("sda2")).is_some(), "LUKS root");
        assert!(format_refusal(&disks, &row("sda3")).is_some(), "fstab");
        assert!(format_refusal(&disks, &row("sda4")).is_some(), "swap");
        assert!(format_refusal(&disks, &row("sdb2")).is_some(), "mounted");
        assert!(format_refusal(&disks, &row("sdb1")).is_none(), "USB ok");
        assert!(poweroff_refusal(&row("sda")).is_some());
        assert!(poweroff_refusal(&row("sdb")).is_none());
        assert!(unmount_refusal(&row("dm-1")).is_some());
        assert!(luks_lock_refusal(&disks, &row("sda2")).is_some());

        assert_eq!(redact_proxy("http://user:pass@proxy.example:3128/x?token=1"),
            "http://proxy.example:3128");
        assert_eq!(redact_proxy("user:pass@host:8080"), "host:8080");
        let addrs = parse_ip_brief("host0@if3 UP 10.0.0.5/24\n");
        assert_eq!(addrs["host0"].0, "10.0.0.5");
        assert_eq!(timezone_from_files("Etc/UTC\n", ""), "Etc/UTC");
        assert_eq!(timezone_from_files("", "/usr/share/zoneinfo/Asia/Karachi"),
            "Asia/Karachi");
        assert_eq!(parse_locales("C\nC.UTF-8\nPOSIX\nen_US.utf8\nen_US.iso88591\nfr_FR.utf8\n").len(), 2);
        assert_eq!(collapse_line("Settings        reports   state"),
            "Settings reports state");
        assert_eq!(collapse_line("  secondary    line"), "  secondary line");
        // Scaling: 150% UI is a smaller framebuffer.
        assert!((ui_scale_to_xrandr(1.5) - 0.6667).abs() < 0.001);
        assert_eq!(xrandr_scale_arg(1.0), "1.0000x1.0000");
        assert!((xrandr_scale_to_ui(ui_scale_to_xrandr(1.25)) - 1.25).abs() < 1e-9);
        // LightDM: off is explicit in the main file.
        let off = lightdm_rewrite("[Seat:*]\nautologin-user=alex\n[LightDM]\nfoo=1\n", "", false);
        assert!(off.contains("autologin-user=\n") || off.contains("autologin-user=\r"));
        assert!(!off.contains("autologin-user=alex"));
        assert!(off.contains("foo=1"));
        let on = lightdm_rewrite("", "alex", true);
        assert!(on.contains("autologin-user=alex"));
        assert!(on.contains("autologin-session=markhor"));
        let pkgs = parse_upgradable(
            "firefox/stable 128.0 amd64 [upgradable from: 127.0]\nListing...\n");
        assert_eq!(pkgs.len(), 1);
        assert!(pkgs[0].contains("firefox"));
        // Default apps: image app claims only declared.
        let claimed = claimed_mimes("image",
            &["image/png", "image/svg+xml"], &["image/png".into()]);
        assert_eq!(claimed, vec!["image/png"]);
    }

}
