// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-control — Control Hub. `markhor-control` prints the hardware probe
//! JSON; `markhor-control gui` opens the tile panel (and becomes the "control"
//! IPC endpoint so later invocations toggle it). Tiles are wired to the
//! real markhor-core backends (v0.0.213): the Wi-Fi/Bluetooth discs toggle
//! the radio/power, the tile body (or its chevron) opens the network /
//! device list (connect with a password prompt, disconnect, pair), and
//! the Sound/Brightness tiles carry draggable sliders (Sound's disc
//! toggles mute). Dark Mode, Focus (Do Not Disturb) and Night Mode
//! keep working; hardware that does not exist is shown as Unavailable
//! with the reason — never faked. Every action logs a CC_ACTION line.

use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;

use markhor_theme::{LiveTheme, Rgba};

type Conn = markhor_x11::Conn;

/// v0.0.19 entrance motion: shared markhor_appkit::Entrance on
/// markhor-theme split duration tokens (0/instant under Reduce Motion).
use markhor_appkit::Entrance;

/// §5.3 hang rule: a backend action that never answers must
/// degrade, not wedge every later action behind
/// "ignored-busy" forever. Service actions get 5 s,
/// network-join/pair actions 10 s; on expiry the UI frees
/// itself and says so (the worker thread may still finish
/// later — its result is dropped, caches revalidate).
fn pending_timeout_ms(tag: &str) -> u64 {
    match tag {
        "wifi-connect" | "bt-pair" | "bt-connect" => 10_000,
        _ => 5_000,
    }
}

fn pending_expired(tag: &str, elapsed_ms: u64) -> bool {
    elapsed_ms >= pending_timeout_ms(tag)
}

/// (alpha, offset) for this frame. Reduce Motion is read live
/// from the current metrics, so toggling it mid-entrance (live
/// theme reload) settles the surface instantly.
fn entrance_frame(e: Option<&Entrance>, m: &markhor_theme::Metrics) -> (f64, f64) {
    match e {
        Some(e) if m.fade_on() => { e.note_frame(); (e.alpha(), e.offset(m)) }
        _ => (1.0, 0.0),
    }
}

/// 2026-12-21: [`markhor_theme::filled_pair`] for a tile's
/// stored Rgba (blue/orange/purple/grey disc colours are
/// Rgba, the central API takes hex). White glyph on the raw
/// orange disc measured 2.06:1, purple 3.52, blue 3.65.
fn tile_pair(c: Rgba) -> (Rgba, Rgba) {
    let q = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    markhor_theme::filled_pair(&format!("#{:02x}{:02x}{:02x}", q(c.0), q(c.1), q(c.2)))
}

fn entrance_active(e: Option<&Entrance>, m: &markhor_theme::Metrics) -> bool {
    m.fade_on() && e.map(|e| e.active() && e.due(m.frame_interval_ms(false))).unwrap_or(false)
}


/// v0.0.152 (owner video review): Control Hub tile
/// geometry from spacing tokens. v0.0.227 (audit D):
/// pad = card_padding (16, same family as Settings/
/// modal cards; grows with font_size), gap = cc_gap
/// token aligned to spacing_md (12; was an invented
/// spacing_md + spacing_xs/2 = 14 matching no other
/// surface — tiles +1 px wide, panel -6 px tall),
/// disc inset = pad, text starts after the disc +
/// spacing_md and ends spacing_md before the tile
/// edge; panel height derived from the tile rows,
/// bottom pad = pad.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct CcGeometry {
    pad: i32,
    gap: i32,
    tile_w: i32,
    tile_h: i32,
    panel_h: i32,
    disc_cx: i32,
    text_x: i32,
    text_w: i32,
}

fn cc_geometry(m: &markhor_theme::Metrics, panel_w: i32, n_tiles: usize) -> CcGeometry {
    let pad = m.card_padding.max(0);
    let gap = m.cc_gap.max(0);
    let disc_d = 32;
    let tile_w = ((panel_w - 2 * pad - gap) / 2).max(1);
    // Tile height covers name + two state lines at the
    // live text size (round-6 font_size 20: the fixed
    // disc-derived 78 clipped the unavailable reason's
    // second line at the tile edge). Default unchanged:
    // text needs 59 < disc-derived 68.
    let name_line = (m.font_size * m.line_height_factor).ceil() as i32;
    let state_line = (m.small_font_size * m.line_height_factor).ceil() as i32;
    let tile_h = (disc_d + 2 * pad + m.spacing_xs)
        .max(name_line + 2 * state_line + 2 * m.spacing_sm);
    let rows = (n_tiles as i32 + 1) / 2;
    let panel_h = 2 * pad + rows * tile_h + (rows - 1).max(0) * gap;
    let text_x = pad + disc_d + m.spacing_md;
    CcGeometry {
        pad,
        gap,
        tile_w,
        tile_h,
        panel_h,
        disc_cx: pad + disc_d / 2,
        text_x,
        text_w: (tile_w - text_x - m.spacing_md).max(1),
    }
}

/// v0.0.213 slider math (pure, unit-tested): pointer x on a
/// track -> 0..=100, and the inverse for the knob centre.
/// The knob centre travels the full track width, so the
/// track ends are exactly 0 and 100.
/// Effective Control Hub panel width (2026-12-30 owner
/// verdict: tile labels truncated "Blueto…/Brightn…/Dark M…").
/// The 320 token left text_w=66px beside the 32px disc —
/// "Bluetooth"/"Brightness" need ~86px at the tile font.
/// Floor the panel at 360 (tile 158, text 86) while still
/// honouring a wider user token; geometry math is unchanged.
fn panel_width(m: &markhor_theme::Metrics) -> i32 {
    // The 360 floor is sized for the default text size;
    // at font_size 20 it left text_w=76 and every label
    // ellipsised ("Blu...", "Bri...", round-6 capture).
    // Grow the floor with the text size: 522 at 20pt,
    // text_w=157, "Brightness" whole.
    // R62: 360 left text_w=86 and the Focus state
    // "Do Not Disturb" ellipsised to "Do Not Dist…"
    // (screenshot-confirmed). 396 -> tile 176,
    // text_w 104, longest state whole.
    let floor = 396 + ((m.font_size - 11.0).max(0.0) * 18.0) as i32;
    m.control_panel_width.clamp(floor.min(640), 640)
}

fn slider_pct_at(x: i32, track_x: i32, track_w: i32) -> i32 {
    if track_w <= 0 {
        return 0;
    }
    (((x - track_x - 8) as f64 / (track_w - 16).max(1) as f64) * 100.0).round().clamp(0.0, 100.0) as i32
}

fn slider_knob_x(pct: i32, track_x: i32, track_w: i32) -> i32 {
    // R55 knob (r=8) contained inside track bounds.
    track_x + 8 + (pct.clamp(0, 100) as f64 / 100.0 * (track_w - 16).max(0) as f64).round() as i32
}

/// An open network needs no password prompt. nmcli reports
/// "--" for open networks; other backends spell it out.
fn wifi_is_open(security: &str) -> bool {
    let sec = security.trim();
    sec.is_empty() || sec == "--" || sec.eq_ignore_ascii_case("open") || sec.eq_ignore_ascii_case("none")
}

/// Wi-Fi tile (on, state) from real backend data: an active
/// network names the tile; visible networks mean the radio
/// is on; an empty scan is reported Off (the backend
/// returns no networks with the radio off).
fn wifi_tile_state(active_ssid: Option<&str>, n_networks: usize) -> (bool, String) {
    match active_ssid {
        Some(ssid) if !ssid.is_empty() => (true, ssid.to_string()),
        _ if n_networks > 0 => (true, "Not connected".into()),
        _ => (false, "Off".into()),
    }
}

/// Bluetooth tile (on, state): the probe's powered flag
/// wins when the controller reports it; otherwise a
/// connected/known device is the honest signal, and a
/// controller with neither is host-managed, not "On".
fn bt_tile_state(powered: Option<bool>, connected: Option<&str>, n_devices: usize) -> (bool, String) {
    if let Some(name) = connected {
        if !name.is_empty() {
            return (true, name.to_string());
        }
    }
    match powered {
        Some(true) => (true, "On".into()),
        Some(false) => (false, "Off".into()),
        None if n_devices > 0 => (true, "On".into()),
        None => (false, "Host-managed".into()),
    }
}

/// Sound tile (on, state) for a known volume: muted or 0%
/// is off, anything audible is on; the state always shows
/// the real percentage.
fn sound_tile_state(volume: i32, muted: bool) -> (bool, String) {
    if muted {
        (false, format!("Muted \u{b7} {}", markhor_appkit::fmt_percent(volume as i64)))
    } else {
        (volume > 0, markhor_appkit::fmt_percent(volume as i64))
    }
}


/// R143: Dark Mode tile (on, state) from stored mode +
/// resolved palette. In Auto at night the desktop IS
/// dark, but the tile read Off (stored mode != "dark")
/// and a click set explicit dark — no visible change,
/// Auto silently lost. On follows the resolved mode;
/// Auto is named in the state.
fn dark_tile_state(mode: &str, resolved: &str) -> (bool, String) {
    let on = resolved == "dark";
    let state = match (mode, on) {
        ("auto", true) => "Auto \u{b7} On",
        ("auto", false) => "Auto \u{b7} Off",
        (_, true) => "On",
        (_, false) => "Off",
    };
    (on, state.into())
}

/// R143: toggling Dark Mode flips the RESOLVED
/// appearance (Auto-dark -> Light, Auto-light -> Dark).
fn dark_next_mode(resolved: &str) -> &'static str {
    if resolved == "dark" { "light" } else { "dark" }
}

/// Night Mode persistence (v0.0.213): the flag lives in
/// control.toml — Theme::save rewrites theme.toml from the
/// Theme struct, which has no night_mode field, so storing
/// it there lost it on every Dark Mode toggle. A legacy
/// theme.toml value is still read (migration) until the
/// next toggle writes control.toml.
fn night_mode_from(control: Option<bool>, theme: Option<bool>) -> bool {
    control.or(theme).unwrap_or(false)
}

/// Keys (pure): an X keysym for a printable Latin-1
/// character is the character itself; everything else
/// (function/navigation/modifier keys) types nothing.
fn keysym_to_char(ks: u32) -> Option<char> {
    if (0x20..=0x7e).contains(&ks) || (0xa0..=0xff).contains(&ks) {
        char::from_u32(ks)
    } else {
        None
    }
}

/// One diagnosable line per user action (v0.0.213).
fn cc_log(action: &str, detail: &str) {
    println!("CC_ACTION {} {}", action, detail);
    markhor_core::log("markhor-control", &format!("CC_ACTION {} {}", action, detail));
}

/// Network row subtitle: "Connected \u{b7} WPA2 \u{b7} 78%".
/// Open networks omit the security word; a negative signal
/// is dBm, a non-negative one is a percentage.
fn wifi_subtitle(active: bool, security: &str, signal: i32) -> String {
    let mut parts: Vec<String> = Vec::new();
    if active {
        parts.push("Connected".into());
    }
    if !wifi_is_open(security) {
        parts.push(markhor_core::names::wifi_security_friendly(security));
    }
    if let Some(l) = markhor_core::names::wifi_signal_label(signal) {
        parts.push(l); // R296
    }
    if parts.is_empty() {
        "Open network".into()
    } else {
        parts.join(" \u{b7} ")
    }
}

/// Device row subtitle: state, plus the MAC when the name
/// is not already the MAC.
fn bt_subtitle(connected: bool, paired: bool, name: &str, mac: &str) -> String {
    let state = if connected {
        "Connected"
    } else if paired {
        "Paired"
    } else {
        "Not paired"
    };
    if mac.is_empty() || name == mac {
        state.to_string()
    } else {
        format!("{} \u{b7} {}", state, mac)
    }
}

/// v0.0.213 views: the tile grid, or the Wi-Fi/Bluetooth
/// list the tile body opens.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum View {
    Tiles,
    Wifi,
    Bluetooth,
    Focus,
}

/// Batch 4: current Focus mode id from notify.toml ("" = off;
/// legacy dnd=true without a mode reads as "dnd").
fn focus_mode() -> String {
    let v = markhor_core::read_toml_json(&markhor_core::config_file("notify.toml"));
    let mode = v.get("focus_mode").and_then(|x| x.as_str()).unwrap_or("").to_string();
    if mode.is_empty() && v.get("dnd").and_then(|b| b.as_bool()).unwrap_or(false) {
        "dnd".to_string()
    } else {
        mode
    }
}

/// Set/clear the Focus mode, keeping the legacy dnd bool in
/// sync (true exactly for the dnd mode).
fn set_focus_mode(mode: &str) {
    let path = markhor_core::config_file("notify.toml");
    let mut v = markhor_core::read_toml_json(&path);
    if let Some(obj) = v.as_object_mut() {
        obj.insert("focus_mode".into(), serde_json::json!(mode));
        obj.insert("dnd".into(), serde_json::json!(mode == "dnd"));
    }
    let _ = markhor_core::write_toml_json(&path, &v);
    cc_log("focus", &format!("mode={}", if mode.is_empty() { "off" } else { mode }));
}

/// One rendered list row (owned display data; the backend
/// structs stay in Control::wifi_nets / bt_devs).
#[derive(Clone)]
struct ListRow {
    title: String,
    subtitle: String,
    button: Option<String>,
    active: bool,
    actionable: bool,
}

/// List-view geometry from spacing tokens (balanced pad on
/// every side, same pad/gap family as the tile grid):
/// header (back + title + radio switch), up to 8 rows,
/// optional password block, optional status line.
#[derive(Clone)]
struct ListLayout {
    header_h: i32,
    row_h: i32,
    rows_y: i32,
    visible: usize,
    panel_h: i32,
    back: (i32, i32, i32, i32),
    toggle: (i32, i32, i32, i32),
    pw_label_y: Option<i32>,
    pw_field: Option<(i32, i32, i32, i32)>,
    pw_connect: (i32, i32, i32, i32),
    pw_cancel: (i32, i32, i32, i32),
    status_y: Option<i32>,
}

fn list_layout(m: &markhor_theme::Metrics, panel_w: i32, n_rows: usize, has_pw: bool, has_status: bool) -> ListLayout {
    let pad = m.card_padding.max(0);
    let gap = m.spacing_sm;
    let header_h = m.menu_item_height + m.spacing_sm;
    let row_h = m.menu_item_height + m.spacing_md;
    let visible = n_rows.clamp(1, 8);
    let rows_y = pad + header_h + gap;
    let mut y = rows_y + visible as i32 * row_h;
    let (mut pw_label_y, mut pw_field) = (None, None);
    let (mut pw_connect, mut pw_cancel) = ((0, 0, 0, 0), (0, 0, 0, 0));
    if has_pw {
        y += gap;
        pw_label_y = Some(y);
        y += m.small_font_size as i32 + m.spacing_xs + m.spacing_xs;
        let field_h = m.menu_item_height + m.spacing_sm;
        pw_field = Some((pad, y, panel_w - 2 * pad, field_h));
        y += field_h + m.spacing_sm;
        let btn_h = m.menu_item_height;
        pw_connect = (panel_w - pad - 92, y, 92, btn_h);
        pw_cancel = (panel_w - pad - 92 - m.spacing_sm - 76, y, 76, btn_h);
        y += btn_h;
    }
    let status_y = if has_status {
        y += gap;
        let sy = y;
        y += m.menu_item_height;
        Some(sy)
    } else {
        None
    };
    ListLayout {
        header_h,
        row_h,
        rows_y,
        visible,
        panel_h: y + pad,
        back: (pad, pad, 32, header_h),
        toggle: (panel_w - pad - 44, pad + (header_h - 24) / 2, 44, 24),
        pw_label_y,
        pw_field,
        pw_connect,
        pw_cancel,
        status_y,
    }
}

fn in_rect(x: i32, y: i32, r: (i32, i32, i32, i32)) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

/// v0.0.224 list scrollbar geometry (card coords):
/// thumb 6 px in the right gutter (x = panel_w-10,
/// rows end at panel_w-pad), track = rows viewport,
/// row units. ONE helper for paint + press/drag.
/// Returns (track_x, track_y, track_h, thumb_y,
/// thumb_h, max_off, page).
fn list_scrollbar(m: &markhor_theme::Metrics, panel_w: i32, l: &ListLayout,
                  total: usize, scroll: usize)
    -> Option<(i32, i32, i32, i32, i32, i32, i32)> {
    let _ = m;
    let max_off = (total as i32 - l.visible as i32).max(0);
    if max_off <= 0 {
        return None;
    }
    let track_y = l.rows_y;
    let track_h = l.visible as i32 * l.row_h;
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        track_y, track_h, l.visible as i32, max_off,
        (scroll as i32).clamp(0, max_off));
    // Thumb 6 px, right gap = spacing XS (4).
    Some((panel_w - markhor_appkit::hw_async::spacing::XS - 6, track_y, track_h, thumb_y, thumb_h,
          max_off, l.visible as i32))
}

/// 2026-12-20 audit S7-001: a tile-sized honest reason. The
/// probe strings are diagnostics ("no wireless interface in
/// /proc/net/wireless or /sys/class/net") and ellipsised to
/// "no wireless i…" on the tile — unreadable. Map the known
/// probe reasons to short human ones (the raw string still
/// goes to the log); unknown reasons pass through and the
/// tile wraps them over two lines.
fn short_reason(id: &str, raw: &str) -> String {
    let r = raw.to_lowercase();
    let short = match id {
        "wifi" if r.contains("wireless") => "No Wi-Fi",
        "bluetooth" if r.contains("controller") => "No Bluetooth",
        "sound" if r.contains("not responding") => "Audio off",
        "sound" if r.contains("audio") => "No audio",
        "brightness" if r.contains("backlight") => "No backlight",
        _ => return raw.to_string(),
    };
    cc_log("unavailable", &format!("id={} raw={:?}", id, raw));
    short.to_string()
}

/// S7-011 tile keyboard: move a 2-column grid selection.
/// `cur` -1 = nothing selected (first arrow/Tab selects 0).
/// Arrows clamp at the grid edges (no wrap past what is being
/// read); Tab/Shift-Tab wrap through every tile.
fn tile_move(cur: i32, n: usize, dx: i32, dy: i32) -> i32 {
    if n == 0 {
        return -1;
    }
    if cur < 0 {
        return 0;
    }
    let (col, row) = (cur % 2, cur / 2);
    let rows = (n as i32 + 1) / 2;
    let col = (col + dx).clamp(0, 1);
    let row = (row + dy).clamp(0, rows - 1);
    (row * 2 + col).min(n as i32 - 1)
}

#[derive(Clone)]
struct Tile {
    /// Module id for control.toml visibility (v0.0.156
    /// Settings > Control Hub): wifi/bluetooth/sound/
    /// brightness/dark/focus/night.
    id: &'static str,
    name: String,
    state: String,
    on: bool,
    available: bool,
    action: String,
    /// Glyph from the vendored mac-style icon themes (v0.0.8), drawn
    /// as a white silhouette on a coloured disc — the macOS Control
    /// Center look. Names verified against the vendored sets.
    icon: &'static str,
    /// Disc colour (tile identity colour, like the Settings sidebar
    /// tile palette — data, not a theme token).
    color: Rgba,
    rect: (i32, i32, i32, i32),
    /// v0.0.213: slider position for the Sound/Brightness
    /// tiles (None = no slider on this tile).
    slider: Option<i32>,
    /// v0.0.213: Wi-Fi/Bluetooth tiles show a chevron —
    /// the tile body opens the list, the disc toggles.
    chevron: bool,
}

fn night_mode_on() -> bool {
    let control = markhor_core::read_toml_json(&markhor_core::config_file("control.toml"))
        .get("night_mode")
        .and_then(|v| v.as_bool());
    // Migration read: pre-v0.0.213 builds stored the flag in
    // theme.toml, where Theme::save wiped it (see
    // night_mode_from). Honour it until the next toggle.
    let theme = markhor_core::read_toml_json(&markhor_core::config_file("theme.toml"))
        .get("night_mode")
        .and_then(|v| v.as_bool());
    night_mode_from(control, theme)
}

/// Returns true only when the gamma change actually
/// ran on a connected output. Round-3 audit: the tile
/// verified the config flag it had just written, so a
/// missing/failing xrandr still reported "verified on".
fn set_night_mode(on: bool) -> bool {
    let mut applied = false;
    // Real effect: warm the display gamma via xrandr (first output).
    if let Ok(text) = markhor_appkit::hw_async::run_timed(
        "xrandr", &[], std::time::Duration::from_secs(3))
    {
        if let Some(line) = text.lines().find(|l| l.contains(" connected")) {
            if let Some(output) = line.split_whitespace().next() {
                // Shared with the markhor-session login re-apply
                // (markhor_core constants) so they cannot diverge.
                let (gamma, bright) = if on {
                    (markhor_core::NIGHT_MODE_GAMMA, markhor_core::NIGHT_MODE_BRIGHTNESS)
                } else {
                    (markhor_core::NEUTRAL_GAMMA, markhor_core::NEUTRAL_BRIGHTNESS)
                };
                applied = markhor_appkit::hw_async::run_timed(
                    "xrandr",
                    &["--output", output, "--gamma", gamma,
                      "--brightness", bright],
                    std::time::Duration::from_secs(3)).is_ok();
            }
        }
    }
    // control.toml, NOT theme.toml: Theme::save rewrites
    // theme.toml from the Theme struct and would drop the
    // flag (v0.0.213). Read-modify-write keeps the
    // show_<module> visibility keys beside it.
    let path = markhor_core::config_file("control.toml");
    let mut v = markhor_core::read_toml_json(&path);
    if let Some(obj) = v.as_object_mut() {
        obj.insert("night_mode".into(), serde_json::json!(on));
    }
    let _ = markhor_core::write_toml_json(&path, &v);
    applied
}

fn build_tiles() -> Vec<Tile> {
    let mk = |id: &'static str, name: &str, state: String, on: bool, available: bool, action: &str, icon: &'static str, color: Rgba| Tile {
        id,
        name: name.into(),
        state,
        on,
        available,
        action: action.into(),
        icon,
        color,
        rect: (0, 0, 0, 0),
        slider: None,
        chevron: false,
    };
    let wifi = markhor_core::probe::wifi();
    let bt = markhor_core::probe::bluetooth();
    let sound = markhor_core::probe::sound();
    let bright = markhor_core::probe::backlight();
    let theme_now = markhor_theme::Theme::load();
    let (dark, dark_state) = dark_tile_state(&theme_now.mode, theme_now.resolved_mode());
    let focus = focus_mode();
    let dnd = !focus.is_empty();
    let stage = markhor_core::read_toml_json(&markhor_core::config_file("wm.toml"))
        .get("stage_manager").and_then(|v| v.as_bool()).unwrap_or(false);
    let blue = Rgba::rgb("#0a84ff");
    // v0.0.213: tile on/state come from the real backends,
    // never hardcoded. The probe decides existence (and
    // gives the honest Unavailable reason); the backend
    // calls decide on/off, the connected name and the
    // slider positions.
    let wifi_tile = match &wifi {
        markhor_core::probe::Probe::Available(_) => {
            let nets = markhor_core::wifi_list();
            let active = nets.iter().find(|n| n.active).map(|n| n.ssid.as_str());
            let (on, state) = wifi_tile_state(active, nets.len());
            let mut t = mk("wifi", "Wi-Fi", state, on, true, "wifi-list", "network-wireless", blue);
            t.chevron = true;
            t
        }
        markhor_core::probe::Probe::Unavailable(r) => mk("wifi", "Wi-Fi", short_reason("wifi", r), false, false, "none", "network-wireless", blue),
    };
    let bt_tile = match &bt {
        markhor_core::probe::Probe::Available(v) => {
            let powered = v.get("powered").and_then(|p| p.as_bool());
            let devices = markhor_core::bt_devices();
            let connected = devices.iter().find(|d| d.connected).map(|d| d.name.as_str());
            let (on, state) = bt_tile_state(powered, connected, devices.len());
            let mut t = mk("bluetooth", "Bluetooth", state, on, true, "bt-list", "bluetooth-active-symbolic", blue);
            t.chevron = true;
            t
        }
        markhor_core::probe::Probe::Unavailable(r) => mk("bluetooth", "Bluetooth", short_reason("bluetooth", r), false, false, "none", "bluetooth-active-symbolic", blue),
    };
    let sound_tile = match markhor_core::sound_volume() {
        Some(vol) => {
            let muted = markhor_core::sound_muted();
            let (on, state) = sound_tile_state(vol, muted);
            // Wave glyph by level (0/muted, low, mid, high).
            let icon = match markhor_core::volume_waves(Some(vol), muted) {
                0 => "audio-volume-muted-symbolic",
                1 => "audio-volume-low-symbolic",
                2 => "audio-volume-medium-symbolic",
                _ => "audio-volume-high-symbolic",
            };
            let mut t = mk("sound", "Sound", state, on, true, "sound-mute", icon, Rgba::rgb("#8e8e93"));
            t.slider = Some(vol.clamp(0, 100));
            t
        }
        None => match &sound {
            // A device exists but no backend can read/set its
            // volume: say so instead of a dead slider.
            markhor_core::probe::Probe::Available(_) => mk("sound", "Sound", "No output control".into(), false, false, "none", "audio-volume-high-symbolic", Rgba::rgb("#8e8e93")),
            markhor_core::probe::Probe::Unavailable(r) => mk("sound", "Sound", short_reason("sound", r), false, false, "none", "audio-volume-high-symbolic", Rgba::rgb("#8e8e93")),
        },
    };
    let bright_tile = match markhor_appkit::hw_async::brightness_pct() {
        Some(pct) => {
            let pct = pct.clamp(0, 100);
            let mut t = mk("brightness", "Brightness", markhor_appkit::fmt_percent(pct as i64), pct > 0, true, "none", "display-brightness-symbolic", Rgba::rgb("#ff9f0a"));
            t.slider = Some(pct);
            t
        }
        None => match &bright {
            markhor_core::probe::Probe::Available(v) => {
                let pct = v.get("percent").and_then(|b| b.as_i64()).unwrap_or(-1);
                let state = if pct >= 0 { format!("{} \u{b7} host", markhor_appkit::fmt_percent(pct as i64)) } else { "Controlled by host".into() };
                mk("brightness", "Brightness", state, false, false, "none", "display-brightness-symbolic", Rgba::rgb("#ff9f0a"))
            }
            markhor_core::probe::Probe::Unavailable(r) => mk("brightness", "Brightness", short_reason("brightness", r), false, false, "none", "display-brightness-symbolic", Rgba::rgb("#ff9f0a")),
        },
    };
    let tiles = vec![
        wifi_tile,
        bt_tile,
        sound_tile,
        bright_tile,
        mk("dark", "Dark Mode", dark_state, dark, true, "dark", "weather-clear-night", Rgba::rgb("#3a3a3c")),
        mk(
            "focus",
            // v0.0.16: macOS calls this tile "Focus"; the long
            // name ellipsised at tile width.
            "Focus",
            if dnd { markhor_core::focus_mode_label(&focus).unwrap_or("On").into() } else { "Off".into() },
            dnd,
            true,
            "dnd",
            "notification-disabled-symbolic",
            Rgba::rgb("#bf5af2"),
        ),
        mk(
            "stage", "Stage Mgr",
            if stage { "On".into() } else { "Off".into() },
            stage,
            true,
            "stage",
            "view-grid-symbolic",
            Rgba::rgb("#5e5ce6"),
        ),
        mk(
            "night", "Night Mode",
            if night_mode_on() { "On".into() } else { "Off".into() },
            night_mode_on(),
            true,
            "night",
            "night-light-symbolic",
            Rgba::rgb("#ff9f0a"),
        ),
    ];
    // v0.0.156: Settings > Control Hub module
    // visibility (control.toml show_<id>, default shown).
    // Read on every build_tiles (open + after dispatch),
    // so a Settings toggle applies next open, comp-on and
    // comp-off alike (same tile list either way).
    let cfg = markhor_core::read_toml_json(&markhor_core::config_file("control.toml"));
    tiles.into_iter()
        .filter(|t| cfg.get(&format!("show_{}", t.id))
            .and_then(|v| v.as_bool()).unwrap_or(true))
        .collect()
}

/// Batch B placeholder tiles shown instantly on first open
/// while the worker fetch runs: real module set (visibility
/// from control.toml), sliders at last-known positions,
/// states say Loading instead of faking backend state.
fn placeholder_tiles() -> Vec<Tile> {
    let mk = |id: &'static str, name: &str, icon: &'static str, color: Rgba,
              slider: Option<i32>, chevron: bool| Tile {
        id, name: name.into(), state: "Loading\u{2026}".into(), on: false,
        available: true, action: "none".into(), icon, color,
        rect: (0, 0, 0, 0), slider, chevron,
    };
    let blue = Rgba::rgb("#0a84ff");
    let tiles = vec![
        mk("wifi", "Wi-Fi", "network-wireless", blue, None, true),
        mk("bluetooth", "Bluetooth", "bluetooth-active-symbolic", blue, None, true),
        mk("sound", "Sound", "audio-volume-high-symbolic", Rgba::rgb("#8e8e93"),
           markhor_appkit::hw_async::last_known_slider("volume"), false),
        mk("brightness", "Brightness", "display-brightness-symbolic", Rgba::rgb("#ff9f0a"),
           markhor_appkit::hw_async::last_known_slider("brightness"), false),
        mk("dark", "Dark Mode", "weather-clear-night", Rgba::rgb("#3a3a3c"), None, false),
        mk("focus", "Focus", "notification-disabled-symbolic", Rgba::rgb("#bf5af2"), None, false),
        mk("stage", "Stage Mgr", "view-grid-symbolic", Rgba::rgb("#5e5ce6"), None, false),
        mk("night", "Night Mode", "night-light-symbolic", Rgba::rgb("#ff9f0a"), None, false),
    ];
    let cfg = markhor_core::read_toml_json(&markhor_core::config_file("control.toml"));
    tiles.into_iter()
        .filter(|t| cfg.get(&format!("show_{}", t.id))
            .and_then(|v| v.as_bool()).unwrap_or(true))
        .collect()
}

fn fetch_wifi_nets() -> Vec<markhor_core::WifiNetwork> {
    let mut nets = markhor_core::wifi_list();
    nets.sort_by(|a, b| {
        b.active.cmp(&a.active).then(b.signal.cmp(&a.signal)).then(a.ssid.cmp(&b.ssid))
    });
    nets
}

fn fetch_bt_devs() -> (Vec<markhor_core::BtDevice>, Option<bool>) {
    let mut devs = markhor_core::bt_devices();
    devs.sort_by(|a, b| {
        b.connected.cmp(&a.connected).then(b.paired.cmp(&a.paired)).then(a.name.cmp(&b.name))
    });
    let powered = match markhor_core::probe::bluetooth() {
        markhor_core::probe::Probe::Available(v) => v.get("powered").and_then(|p| p.as_bool()),
        markhor_core::probe::Probe::Unavailable(_) => None,
    };
    (devs, powered)
}

/// §6.1 verify-readback verdict: a tile toggle is only
/// "done" when the backend reads back the requested state.
/// `None` readback = backend cannot prove state either way
/// (e.g. Wi-Fi operstate "unknown" with no association) —
/// reported as unverified, never as success or failure.
fn verify_readback(what: &str, want_on: bool, readback: Option<bool>) -> Result<String, String> {
    match readback {
        Some(got) if got == want_on => Ok(format!("{} verified {}", what, if want_on { "on" } else { "off" })),
        Some(got) => Err(format!(
            "{} did not turn {} (still {}). Check the hardware switch / service and try again.",
            what, if want_on { "on" } else { "off" }, if got { "on" } else { "off" })),
        None => Ok(format!("{} set (state could not be verified)", what)),
    }
}

/// Poll a readback closure on the worker thread until it
/// proves the wanted state or the settle window ends.
fn readback_settle<F: Fn() -> Option<bool>>(want_on: bool, read: F) -> Option<bool> {
    let mut last = read();
    for _ in 0..6 {
        if last == Some(want_on) {
            return last;
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
        last = read();
    }
    last
}

fn wifi_readback() -> Option<bool> {
    match markhor_core::probe::wifi() {
        markhor_core::probe::Probe::Available(v) => {
            match v.get("state").and_then(|x| x.as_str()) {
                Some("up") => Some(true),
                Some("down") => Some(false),
                _ => None,
            }
        }
        markhor_core::probe::Probe::Unavailable(_) => None,
    }
}

fn bt_readback() -> Option<bool> {
    match markhor_core::probe::bluetooth() {
        markhor_core::probe::Probe::Available(v) =>
            v.get("powered").and_then(|x| x.as_bool()),
        markhor_core::probe::Probe::Unavailable(_) => None,
    }
}

struct Control {
    conn: Conn,
    screen: usize,
    root: Window,
    atoms: markhor_x11::Atoms,
    win: Window,
    win_x: i32,
    win_y: i32,
    /// Popup shadow margin (item K1): the window is the card +
    /// 2×mg; all drawing/hit coords are card-relative via this.
    /// Item P1: recomputed on every show — 0 under comp-off.
    mg: i32,
    /// Item P8: popup epoch we set when shown + grab state.
    epoch: u32,
    epoch_atom: Atom,
    grabbed: bool,
    theme: LiveTheme,
    icons: markhor_render::IconCache,
    glyphs: markhor_render::GlyphCache,
    tiles: Vec<Tile>,
    /// v0.0.213 interactive state: current view, the list
    /// data behind it, the password prompt, the transient
    /// status line, the in-flight async backend action
    /// (connect/pair/toggle run off-thread so the popup
    /// never freezes), and an in-progress slider drag
    /// (tile id, track rect, current pct, last apply).
    view: View,
    wifi_nets: Vec<markhor_core::WifiNetwork>,
    bt_devs: Vec<markhor_core::BtDevice>,
    list_on: bool,
    list_sel: i32,
    list_scroll: usize,
    /// v0.0.224 list scrollbar thumb drag + last
    /// scroll instant + server keymap snapshot. The
    /// list had wheel/keys only, no thumb at all.
    list_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    list_last_scroll: std::time::Instant,
    keymap: Option<markhor_appkit::Keymap>,
    password: Option<(String, String)>,
    status: Option<String>,
    status_at: Option<std::time::Instant>,
    pending: Option<(std::sync::mpsc::Receiver<(String, Result<String, String>)>, std::time::Instant, String)>,
    /// Batch B SWR caches: tiles/list render instantly from
    /// cache (placeholder on first open), workers refresh
    /// nmcli/bluetoothctl/pactl/probes with deadlines.
    /// (Was: build_tiles + refresh_list synchronously on
    /// every open/click/release — seconds when a backend
    /// was slow, forever when one hung.)
    tiles_cache: markhor_appkit::hw_async::Swr<Vec<Tile>>,
    wifi_cache: markhor_appkit::hw_async::Swr<Vec<markhor_core::WifiNetwork>>,
    bt_cache: markhor_appkit::hw_async::Swr<(Vec<markhor_core::BtDevice>, Option<bool>)>,
    /// Latest-wins slider applier: sound via timed pactl,
    /// brightness via logind-first hw_async path.
    slider_applier: markhor_appkit::hw_async::LatestWins,
    drag: Option<(&'static str, (i32, i32, i32, i32), i32, std::time::Instant)>,
    /// Card height of the last draw (view/status dependent)
    /// — the window resizes to it and outside-click
    /// hit-testing uses it.
    panel_h_cur: i32,
    hit_back: (i32, i32, i32, i32),
    hit_toggle: (i32, i32, i32, i32),
    hit_pw_connect: (i32, i32, i32, i32),
    hit_pw_cancel: (i32, i32, i32, i32),
    slider_rects: Vec<(&'static str, (i32, i32, i32, i32))>,
    list_layout_cur: Option<ListLayout>,
    /// Frosted backdrop snapshot (v0.0.7), refreshed on every show.
    bg: Option<cairo::ImageSurface>,
    /// v0.0.19 entrance motion (MotionKind::ControlHub).
    entrance: Option<Entrance>,
    /// v0.0.38: retained scene (shadow/backdrop + card +
    /// per-tile nodes) — a settled toggle repaints/presents
    /// only the changed tile; entrance damage is the card
    /// bounds, never the shadow margin.
    scene: markhor_render::scene::Scene,
    /// Bumped per frost snapshot so the card node notices a
    /// fresh backdrop.
    bg_gen: u64,
    /// Alpha of the previous draw: the first settled frame
    /// also presents via block diff (opacity-change bounds
    /// damage would re-present the whole card once).
    prev_alpha: f64,
    exposes: u32,
    /// (mg, w, h) the window shape was last set for (v0.0.53).
    shaped_key: (i32, i32, i32),
    /// Last CC_GEOMETRY logged (w, h, tile_w). v0.0.152.
    geo_logged: (i32, i32, i32),
    /// S7-011: keyboard-selected tile (-1 = none).
    tile_sel: i32,
}

impl Control {
    /// Rows for the current list view (owned display data),
    /// including the honest empty-state row.
    fn list_rows(&self) -> Vec<ListRow> {
        match self.view {
            View::Wifi => {
                if self.wifi_nets.is_empty() && self.wifi_cache.get().is_none() {
                    vec![ListRow {
                        title: if self.wifi_cache.timed_out {
                            "Wi-Fi scan timed out".into()
                        } else {
                            "Scanning for networks\u{2026}".into()
                        },
                        subtitle: if self.wifi_cache.timed_out {
                            "NetworkManager did not respond — reopen to retry".into()
                        } else {
                            "Reading current state".into()
                        },
                        button: None,
                        active: false,
                        actionable: false,
                    }]
                } else if self.wifi_nets.is_empty() {
                    vec![ListRow {
                        title: "No networks found".into(),
                        subtitle: if self.list_on { "No Wi-Fi networks in range".into() } else { "Wi-Fi is off".into() },
                        button: None,
                        active: false,
                        actionable: false,
                    }]
                } else {
                    self.wifi_nets
                        .iter()
                        .map(|n| ListRow {
                            title: n.ssid.clone(),
                            subtitle: wifi_subtitle(n.active, &n.security, n.signal),
                            button: Some(if n.active { "Disconnect".into() } else { "Connect".into() }),
                            active: n.active,
                            actionable: true,
                        })
                        .collect()
                }
            }
            View::Bluetooth => {
                if self.bt_devs.is_empty() && self.bt_cache.get().is_none() {
                    vec![ListRow {
                        title: if self.bt_cache.timed_out {
                            "Bluetooth scan timed out".into()
                        } else {
                            "Scanning for devices\u{2026}".into()
                        },
                        subtitle: if self.bt_cache.timed_out {
                            "BlueZ did not respond — reopen to retry".into()
                        } else {
                            "Reading current state".into()
                        },
                        button: None,
                        active: false,
                        actionable: false,
                    }]
                } else if self.bt_devs.is_empty() {
                    vec![ListRow {
                        title: "No devices found".into(),
                        subtitle: if self.list_on { "No Bluetooth devices in range".into() } else { "Bluetooth is off".into() },
                        button: None,
                        active: false,
                        actionable: false,
                    }]
                } else {
                    self.bt_devs
                        .iter()
                        .map(|d| ListRow {
                            title: d.name.clone(),
                            subtitle: bt_subtitle(d.connected, d.paired, &d.name, &d.mac),
                            button: Some(
                                if d.connected {
                                    "Disconnect"
                                } else if d.paired {
                                    "Connect"
                                } else {
                                    "Pair"
                                }
                                .into(),
                            ),
                            active: d.connected,
                            actionable: true,
                        })
                        .collect()
                }
            }
            View::Focus => {
                let cur = focus_mode();
                let mut rows = vec![ListRow {
                    title: "Off".into(),
                    subtitle: "All notifications show".into(),
                    button: Some(if cur.is_empty() { "On".into() } else { "Select".into() }),
                    active: cur.is_empty(),
                    actionable: true,
                }];
                for (id, label, desc) in markhor_core::FOCUS_MODES {
                    rows.push(ListRow {
                        title: label.to_string(),
                        subtitle: desc.to_string(),
                        button: Some(if cur == *id { "On".into() } else { "Select".into() }),
                        active: cur == *id,
                        actionable: true,
                    });
                }
                rows
            }
            View::Tiles => Vec::new(),
        }
    }

    fn list_len(&self) -> usize {
        match self.view {
            // max(1): the loading/empty row is a real row.
            View::Wifi => self.wifi_nets.len().max(1),
            View::Bluetooth => self.bt_devs.len().max(1),
            View::Focus => markhor_core::FOCUS_MODES.len() + 1,
            View::Tiles => 0,
        }
    }

    /// Retained-mode Control Hub (v0.0.38): shadow/backdrop
    /// node (full window, painted once per show) + frosted card
    /// node + one node per tile. A settled toggle repaints and
    /// presents only the changed tile; unchanged tiles present
    /// 0. Entrance frames present via changed-block diff
    /// (Scene::frame_present_changed) with rasters cached — a
    /// fade changes every node's opacity, so bounds damage
    /// would be the whole card per frame, and the 68px shadow
    /// margin is never re-presented. Named
    /// deltas: the shadow is full-strength from the first
    /// entrance frame (it no longer fades with the card), the
    /// settle offset is rounded to whole pixels, and tile text
    /// uses grayscale AA (transparent retained raster over the
    /// frosted card, as Moonlight rows already do).
    /// v0.0.213: the Wi-Fi/Bluetooth list is one content node
    /// over the same card; the card height follows the view
    /// (and the status line), resizing the window in place.
    fn draw(&mut self) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let w = panel_width(&m);
        let geo = cc_geometry(&m, w, self.tiles.len());
        let rows = self.list_rows();
        let layout = if self.view == View::Tiles {
            None
        } else {
            Some(list_layout(&m, w, rows.len(), self.password.is_some(), self.status.is_some()))
        };
        // Tiles view: the status line sits in its own row
        // under the grid, bottom pad preserved.
        let tiles_status_y = geo.panel_h - geo.pad + geo.gap;
        let h = match &layout {
            Some(l) => l.panel_h,
            None => {
                if self.status.is_some() {
                    geo.panel_h + geo.gap + m.menu_item_height
                } else {
                    geo.panel_h
                }
            }
        };
        if self.geo_logged != (w, h, geo.tile_w) {
            self.geo_logged = (w, h, geo.tile_w);
            println!(
                "CC_GEOMETRY panel_w={} panel_h={} tiles={} pad={} gap={} tile_w={} tile_h={} disc_cx={} text_x={} text_w={} right_inset={} view={:?}",
                w, h, self.tiles.len(), geo.pad, geo.gap, geo.tile_w, geo.tile_h, geo.disc_cx,
                geo.text_x, geo.text_w, geo.tile_w - geo.text_x - geo.text_w, self.view
            );
        }
        let mg = self.mg;
        if self.panel_h_cur != 0 && self.panel_h_cur != h {
            let _ = self.conn.configure_window(
                self.win,
                &ConfigureWindowAux::new()
                    .x((self.win_x - mg) as i32)
                    .y((self.win_y - mg) as i32)
                    .width((w + 2 * mg) as u32)
                    .height((h + 2 * mg) as u32),
            );
            self.scene.invalidate_present();
        }
        self.panel_h_cur = h;
        self.list_layout_cur = layout.clone();
        if let Some(l) = &layout {
            self.hit_back = l.back;
            self.hit_toggle = l.toggle;
            self.hit_pw_connect = l.pw_connect;
            self.hit_pw_cancel = l.pw_cancel;
        }
        let (alpha, dy) = entrance_frame(self.entrance.as_ref(), &m);
        // v0.1.4 stage 2: comp-off the opaque shaped window
        // SLIDES down into place (no alpha, no backdrop);
        // comp-on keeps fade+drop inside the shadow margin.
        let (alpha, dy) = if mg > 0 { (alpha, -dy) } else {
            markhor_appkit::slide_window(&self.conn, self.win,
                self.win_x, self.win_y - dy.round() as i32);
            (1.0, 0.0)
        };
        if self.shaped_key != (mg, w, h) {
            self.shaped_key = (mg, w, h);
            if mg == 0 {
                markhor_render::shape_window_rounded(&self.conn, self.win, 0, 0, w, h, m.popover_card_radius);
            } else {
                markhor_render::clear_window_shape(&self.conn, self.win);
            }
        }
        let dy_i = dy.round() as i32;

        // Tile geometry (hit rects recorded for dispatch).
        let (gap, tile_w, tile_h) = (geo.gap, geo.tile_w, geo.tile_h);
        let x0 = geo.pad;
        let mut y = geo.pad;
        let mut tile_rects: Vec<(i32, i32, i32, i32)> = Vec::new();
        self.slider_rects.clear();
        for i in 0..self.tiles.len() {
            let x = x0 + (i as i32 % 2) * (tile_w + gap);
            if i % 2 == 0 && i > 0 {
                y += tile_h + gap;
            }
            self.tiles[i].rect = (x, y, tile_w, tile_h);
            tile_rects.push((x, y, tile_w, tile_h));
            if self.tiles[i].slider.is_some() && self.tiles[i].available {
                // Track rect; the hit rect grows by spacing_sm
                // above/below so the 6px track is grabbable.
                let track = (
                    x + m.spacing_md,
                    y + tile_h - m.spacing_md - 6,
                    tile_w - 2 * m.spacing_md,
                    6,
                );
                self.slider_rects.push((self.tiles[i].id, track));
            }
        }

        let common = {
            let mut v = VersionBuilder::new();
            v.u64(self.theme.generation)
                .i32(mg)
                .i32(w)
                .i32(h)
                .i32(self.win_x)
                .i32(self.win_y)
                .bool(self.bg.is_some())
                .u64(self.bg_gen)
                .str(&t.icon_theme)
                .bool(m.mac_style_icons)
                .bool(m.differentiate_without_colour);
            v.finish()
        };
        let tiles = self.tiles.clone();
        let tile_sel = self.tile_sel;
        let mut specs: Vec<NodeSpec> = vec![
            NodeSpec::new(1, Bounds::new(0, 0, w + 2 * mg, h + 2 * mg), common),
            NodeSpec::new(2, Bounds::new(mg, mg + dy_i, w, h), common).with_opacity(alpha),
        ];
        if self.view == View::Tiles {
            for (i, tile) in tiles.iter().enumerate() {
                let (x, y, tw, th) = tile_rects[i];
                // Tile raster is transparent over the card node, so
                // it does not hash the frost snapshot — a fresh
                // backdrop repaints the card and the scene
                // recomposites cached tiles into the damage.
                let version = {
                    let mut v = VersionBuilder::new();
                    v.u64(self.theme.generation)
                        .str(&t.icon_theme)
                        .bool(m.mac_style_icons)
                        .str(tile.id)
                        .str(&tile.name)
                        .str(&tile.state)
                        .bool(tile.on)
                        .bool(tile.available)
                        .bool(tile.chevron)
                        .i64(tile.slider.map(|p| p as i64).unwrap_or(-1))
                        .str(tile.icon)
                        .f64(tile.color.0)
                        .f64(tile.color.1)
                        .f64(tile.color.2)
                        .bool(self.tile_sel == i as i32);
                    v.finish()
                };
                specs.push(
                    NodeSpec::new(100 + i as u64, Bounds::new(mg + x, mg + dy_i + y, tw, th), version)
                        .with_opacity(alpha),
                );
            }
            if self.status.is_some() {
                let version = {
                    let mut v = VersionBuilder::new();
                    v.u64(self.theme.generation).str(self.status.as_deref().unwrap_or(""));
                    v.finish()
                };
                specs.push(
                    NodeSpec::new(
                        60,
                        Bounds::new(mg + geo.pad, mg + dy_i + tiles_status_y, w - 2 * geo.pad, m.menu_item_height),
                        version,
                    )
                    .with_opacity(alpha),
                );
            }
        } else {
            let version = {
                let mut v = VersionBuilder::new();
                v.u64(self.theme.generation)
                    .str(&format!("{:?}", self.view))
                    .bool(self.list_on)
                    .bool(self.pending.is_some())
                    .i32(self.list_sel)
                    .i64(self.list_scroll as i64)
                    .bool(markhor_appkit::scrollbar_shown(
                        &m.scrollbar_visibility,
                        self.list_sb_drag.is_some(),
                        self.list_last_scroll.elapsed().as_millis()))
                    .str(self.status.as_deref().unwrap_or(""))
                    .str(self.password.as_ref().map(|(s, _)| s.as_str()).unwrap_or(""))
                    .i64(self.password.as_ref().map(|(_, p)| p.chars().count() as i64).unwrap_or(-1));
                for r in &rows {
                    v.str(&r.title).str(&r.subtitle).str(r.button.as_deref().unwrap_or("")).bool(r.active);
                }
                v.finish()
            };
            specs.push(NodeSpec::new(50, Bounds::new(mg, mg + dy_i, w, h), version).with_opacity(alpha));
        }

        let icons = &mut self.icons;
        let glyphs = &mut self.glyphs;
        let bg = &self.bg;
        let conn = &self.conn;
        let (screen, root, win) = (self.screen, self.root, self.win);
        let _ = (screen, root);
        let (win_x, win_y) = (self.win_x, self.win_y);
        let view = self.view;
        let list_on = self.list_on;
        let list_sel = self.list_sel;
        let list_scroll = self.list_scroll;
        let list_sb_shown = markhor_appkit::scrollbar_shown(
            &m.scrollbar_visibility,
            self.list_sb_drag.is_some(),
            self.list_last_scroll.elapsed().as_millis());
        let status = self.status.clone();
        let pw_ssid = self.password.as_ref().map(|(s, _)| s.clone());
        let pw_len = self.password.as_ref().map(|(_, p)| p.chars().count()).unwrap_or(0);
        let painter = &mut |id, ctx: &cairo::Context, _nw, _nh| {
            match id {
                1 => {
                    // Item P1: comp-off corners show the
                    // wallpaper, not black; comp-on this node is
                    // the drop shadow only.
                    if mg > 0 {
                        ctx.translate(mg as f64, mg as f64);
                        markhor_render::draw_shadow(ctx, &m, 4.0, 2.0, (w - 8) as f64, (h - 8) as f64, m.popover_card_radius);
                    }
                }
                2 => {
                    // Frosted glass (v0.0.7): blurred desktop
                    // snapshot under a menu tint at the
                    // translucency_alpha token; flat 0.92 fill is
                    // the no-snapshot fallback. Node-local coords
                    // are card coords.
                    let (ix, iy, iw, ih) = if mg == 0 { (0.0, 0.0, w as f64, h as f64) } else { (4.0, 2.0, (w - 8) as f64, (h - 8) as f64) };
                    if mg > 0 {
                        if let Some(bg) = bg {
                        ctx.save().unwrap();
                        markhor_render::rounded_rect(ctx, ix, iy, iw, ih, m.popover_card_radius);
                        ctx.clip();
                        let _ = ctx.set_source_surface(bg, 0.0, 0.0); // region frost, card-aligned
                        let _ = ctx.paint();
                        ctx.restore().unwrap();
                        markhor_render::fill_rounded(ctx, ix, iy, iw, ih, m.popover_card_radius, t.colors.c(&t.colors.menu_background).with_alpha(m.effective_translucency_alpha()));
                        } else {
                            markhor_render::fill_rounded(ctx, ix, iy, iw, ih, m.popover_card_radius, t.colors.c(&t.colors.menu_background).with_alpha(m.popup_card_alpha(false)));
                        }
                    } else {
                        markhor_render::fill_rounded(ctx, ix, iy, iw, ih, m.popover_card_radius, t.colors.c(&t.colors.menu_background).with_alpha(1.0));
                    }
                    markhor_render::stroke_rounded(ctx, ix, iy, iw, ih, m.popover_card_radius, t.colors.c(&t.colors.border).with_alpha(0.5), 1.0);
                }
                60 => {
                    // Tiles-view status line (node-local coords).
                    let mut fo = cairo::FontOptions::new().unwrap();
                    fo.set_antialias(cairo::Antialias::Gray);
                    ctx.set_font_options(&fo);
                    if let Some(s) = &status {
                        markhor_render::draw_text_box_vcenter(ctx, 0.0, 0.0, (w - 2 * geo.pad) as f64, m.menu_item_height as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), s, false);
                    }
                }
                50 => {
                    // Wi-Fi / Bluetooth list (card coords).
                    let Some(l) = &layout else { return };
                    let mut fo = cairo::FontOptions::new().unwrap();
                    fo.set_antialias(cairo::Antialias::Gray);
                    ctx.set_font_options(&fo);
                    let pad = geo.pad;
                    let text = t.colors.c(&t.colors.text);
                    let secondary = t.colors.c(&t.colors.text_secondary);
                    let accent = t.colors.c(&t.colors.accent);
                    // 2026-12-21: text-bearing fills (selected
                    // row, Connect) use the pair; raw accent
                    // stays for the switch pill, field stroke
                    // and accent text/wash on the surface.
                    let (accent_fill, accent_ink) = t.colors.accent_pair();
                    // Header: back chevron, title, radio switch.
                    glyphs.draw(ctx, "lucide:chevron-left", (l.back.0 + 8) as f64, (l.back.1 + (l.header_h - 16) / 2) as f64, 16.0, text);
                    let title = match view { View::Wifi => "Wi-Fi", View::Focus => "Focus", _ => "Bluetooth" };
                    markhor_render::draw_text_box_vcenter(ctx, (l.back.0 + l.back.2 + m.spacing_sm) as f64, pad as f64, (l.toggle.0 - l.back.0 - l.back.2 - 2 * m.spacing_sm) as f64, l.header_h as f64, &m.font_family, m.font_size, markhor_render::Weight::Semibold, text, title, false);
                    // Switch pill: accent + knob right when on,
                    // border grey + knob left when off.
                    let (tx, ty, _tw2, _th2) = l.toggle;
                    markhor_appkit::draw_switch(ctx, tx as f64, ty as f64,
                        if list_on { 1.0 } else { 0.0 },
                        markhor_appkit::ControlState::default(), &m, &t);
                    // Rows.
                    for vi in 0..l.visible {
                        let idx = list_scroll + vi;
                        let Some(row) = rows.get(idx) else { break };
                        let ry = l.rows_y + vi as i32 * l.row_h;
                        let selected = row.actionable && list_sel == idx as i32;
                        let pill = if selected {
                            accent_fill
                        } else {
                            t.colors.c(&t.colors.surface).with_alpha(0.5)
                        };
                        markhor_render::fill_rounded(ctx, pad as f64, (ry + 2) as f64, (w - 2 * pad) as f64, (l.row_h - 4) as f64, m.selection_radius, pill);
                        let fg = if selected { accent_ink } else { text };
                        // Full ink on the fill, not 0.8 alpha:
                        // translucent white on a 4.6:1 blue
                        // measures 3.50:1. Size/weight still
                        // carry the hierarchy.
                        let sub = if selected { fg } else { secondary };
                        if row.active {
                            glyphs.draw(ctx, "lucide:check", (pad + m.spacing_md) as f64, (ry + (l.row_h - 16) / 2) as f64, 16.0, fg);
                        }
                        let btn_w = 96;
                        let btn_x = w - pad - m.spacing_sm - btn_w;
                        let title_x = pad + m.spacing_md + 22;
                        let title_w = if row.button.is_some() {
                            btn_x - m.spacing_sm - title_x
                        } else {
                            w - pad - m.spacing_md - title_x
                        };
                        markhor_render::draw_text_box_vcenter(ctx, title_x as f64, (ry + 3) as f64, title_w as f64, (l.row_h / 2) as f64, &m.font_family, m.font_size, markhor_render::Weight::Semibold, fg, &row.title, false);
                        markhor_render::draw_text_box_vcenter(ctx, title_x as f64, (ry + l.row_h / 2) as f64, title_w as f64, (l.row_h / 2 - 3) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, sub, &row.subtitle, false);
                        if let Some(btn) = &row.button {
                            let btn_y = ry + (l.row_h - m.menu_item_height) / 2;
                            // Shade away from the ink: the old
                            // white-0.25 button under white text
                            // lightened its own fill to ~3.1:1.
                            let btn_bg = if selected {
                                if fg.0 > 0.5 { Rgba(0.0, 0.0, 0.0, 0.20) }
                                else { Rgba(1.0, 1.0, 1.0, 0.35) }
                            } else {
                                accent.with_alpha(0.15)
                            };
                            markhor_render::fill_rounded(ctx, btn_x as f64, btn_y as f64, btn_w as f64, m.menu_item_height as f64, m.selection_radius, btn_bg);
                            markhor_render::draw_text_box_vcenter(ctx, btn_x as f64, btn_y as f64, btn_w as f64, m.menu_item_height as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, if selected { fg } else { accent }, btn, true);
                        }
                    }
                    // v0.0.224 list scrollbar thumb.
                    if list_sb_shown {
                        if let Some((tx, _ty, _th, thumb_y, thumb_h, _, _)) =
                            list_scrollbar(&m, w, l, rows.len(), list_scroll) {
                            markhor_render::fill_rounded(ctx, tx as f64, thumb_y as f64,
                                markhor_appkit::SCROLLBAR_THUMB_W, thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0,
                                secondary.with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
                        }
                    }
                    // Password prompt.
                    if let (Some(ssid), Some(label_y), Some(field)) = (&pw_ssid, l.pw_label_y, l.pw_field) {
                        markhor_render::draw_text_box_vcenter(ctx, pad as f64, label_y as f64, (w - 2 * pad) as f64, (m.small_font_size as i32 + m.spacing_xs) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, secondary, &format!("Password for {}", ssid), false);
                        markhor_render::fill_rounded(ctx, field.0 as f64, field.1 as f64, field.2 as f64, field.3 as f64, m.selection_radius, t.colors.c(&t.colors.surface).with_alpha(0.8));
                        markhor_render::stroke_rounded(ctx, field.0 as f64, field.1 as f64, field.2 as f64, field.3 as f64, m.selection_radius, accent.with_alpha(0.8), 1.0);
                        let shown = if pw_len == 0 {
                            "Password".to_string()
                        } else {
                            "\u{2022}".repeat(pw_len.min(40))
                        };
                        let col = if pw_len == 0 { secondary } else { text };
                        markhor_render::draw_text_box_vcenter(ctx, (field.0 + m.spacing_md) as f64, field.1 as f64, (field.2 - 2 * m.spacing_md) as f64, field.3 as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, col, &shown, false);
                        for (rect, label, primary) in [(l.pw_cancel, "Cancel", false), (l.pw_connect, "Connect", true)] {
                            let bgc = if primary { accent_fill } else { t.colors.c(&t.colors.surface).with_alpha(0.7) };
                            let fgc = if primary { accent_ink } else { text };
                            markhor_render::fill_rounded(ctx, rect.0 as f64, rect.1 as f64, rect.2 as f64, rect.3 as f64, m.selection_radius, bgc);
                            markhor_render::draw_text_box_vcenter(ctx, rect.0 as f64, rect.1 as f64, rect.2 as f64, rect.3 as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, fgc, label, true);
                        }
                    }
                    if let (Some(s), Some(sy)) = (&status, l.status_y) {
                        markhor_render::draw_text_box_vcenter(ctx, pad as f64, sy as f64, (w - 2 * pad) as f64, m.menu_item_height as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, secondary, s, false);
                    }
                }
                _ => {
                    let i = (id - 100) as usize;
                    let Some(tile) = tiles.get(i) else { return };
                    let (x, y, tw, th) = tile_rects[i];
                    // Grayscale AA: tile text lives on a
                    // transparent retained raster over the frosted
                    // card (see spot_paint_header).
                    let mut fo = cairo::FontOptions::new().unwrap();
                    fo.set_antialias(cairo::Antialias::Gray);
                    ctx.set_font_options(&fo);
                    ctx.translate(-x as f64, -y as f64);
                    // 2026-12-21: an on-tile carries name +
                    // state, so it is an opaque filled pair.
                    // Accent at 0.9 alpha over the light card
                    // lightened #0071e3 to 4.06:1 under the
                    // hardcoded white; dark blue was 3.65:1
                    // before the alpha, yellow invisible.
                    let (accent_fill, accent_ink) = t.colors.accent_pair();
                    let bgc = if !tile.available {
                        t.colors.c(&t.colors.surface).with_alpha(0.35)
                    } else if tile.on {
                        accent_fill
                    } else {
                        t.colors.c(&t.colors.surface).with_alpha(0.75)
                    };
                    markhor_render::fill_rounded(ctx, x as f64, y as f64, tw as f64, th as f64, m.control_tile_radius, bgc);
                    if tile_sel == i as i32 {
                        // S7-011 keyboard focus ring.
                        markhor_render::stroke_rounded(ctx, x as f64 + 1.5, y as f64 + 1.5, tw as f64 - 3.0, th as f64 - 3.0, m.control_tile_radius, t.colors.c(&t.colors.accent), 2.5);
                    }
                    let fg = if tile.on && tile.available {
                        accent_ink
                    } else {
                        t.colors.c(&t.colors.text)
                    };
                    // State line + chevron at full ink on the
                    // filled tile (0.75-alpha white on a
                    // 4.6:1 blue = 3.26:1); off-tiles keep
                    // the translucent secondary on surface.
                    let sub = if tile.on && tile.available {
                        fg
                    } else if tile.available {
                        fg.with_alpha(0.75)
                    } else {
                        t.colors.c(&t.colors.text_secondary).with_alpha(0.8)
                    };
                    // Slider tiles shift disc+text up so the
                    // track sits on the bottom inset.
                    let cy = if tile.slider.is_some() {
                        y + (th - m.card_padding) / 2
                    } else {
                        y + th / 2
                    };
                    // Glyph disc (v0.0.8): coloured circle + white
                    // glyph silhouette. Off = grey disc;
                    // unavailable = faint disc + faint glyph.
                    // Disc/glyph are the tile colour's pair,
                    // inverted when on (ink disc, deepened-
                    // colour glyph — same >= 4.6:1 both ways;
                    // raw orange glyph on white was 2.06:1).
                    let (tile_fill, tile_ink) = tile_pair(tile.color);
                    // R62: Off really is a grey disc now
                    // (comment promised it; code painted
                    // the identity colour, so Dark/Stage/
                    // Night Off read as On beside the grey
                    // unavailable discs).
                    let disc_col = if !tile.available {
                        t.colors.c(&t.colors.text_secondary).with_alpha(0.25)
                    } else if tile.on {
                        tile_ink
                    } else {
                        t.colors.c(&t.colors.text_secondary).with_alpha(0.55)
                    };
                    let glyph_col = if !tile.available {
                        t.colors.c(&t.colors.text_secondary).with_alpha(0.6)
                    } else if tile.on {
                        tile_fill
                    } else {
                        Rgba(1.0, 1.0, 1.0, 1.0)
                    };
                    ctx.arc((x + geo.disc_cx) as f64, cy as f64, 16.0, 0.0, std::f64::consts::TAU);
                    markhor_render::set(ctx, disc_col);
                    let _ = ctx.fill();
                    let icon = tile.icon;
                    // S7-001: network-wireless / weather-clear-night
                    // are full-colour opaque app icons, not symbolic
                    // glyphs — tinting their silhouette gave a blank
                    // square. Those tiles use the lucide glyph.
                    let symbolic = !matches!(icon, "network-wireless" | "weather-clear-night");
                    if !symbolic || !icons.draw_icon_tinted(ctx, icon, (x + geo.disc_cx - 9) as f64, (cy - 9) as f64, 18.0, glyph_col) {
                        // Lucide fallback where the mac-style
                        // themes ship no glyph for the tile.
                        let glyph = match icon {
                            "network-wireless" => "lucide:wifi",
                            "bluetooth-active-symbolic" => "lucide:bluetooth",
                            "audio-volume-muted-symbolic" => "lucide:volume-x",
                            "audio-volume-low-symbolic" => "lucide:volume-1",
                            "audio-volume-medium-symbolic" => "lucide:volume-2",
                            "audio-volume-high-symbolic" => "markhor:volume-3",
                            "display-brightness-symbolic" => "lucide:sun",
                            "weather-clear-night" => "lucide:moon",
                            "notification-disabled-symbolic" => "lucide:bell-off",
                            "night-light-symbolic" => "lucide:eye",
                            "view-grid-symbolic" => "lucide:layout-grid",
                            _ => "",
                        };
                        if !glyph.is_empty() {
                            glyphs.draw(ctx, glyph, (x + geo.disc_cx - 9) as f64, (cy - 9) as f64, 18.0, glyph_col);
                        }
                    }
                    // Item M2: name + state ink-centred in their
                    // halves of the tile, box-limited to the
                    // tile's text width (minus the chevron zone).
                    // v0.0.154 Differentiate Without Colour:
                    // an on-tile is otherwise colour-only
                    // (accent fill); add a checkmark shape cue.
                    if m.differentiate_without_colour && tile.on && tile.available {
                        let check_x = if tile.chevron { x + tw - 22 - m.spacing_md } else { x + tw - 22 };
                        glyphs.draw(ctx, "lucide:check", check_x as f64, (y + 6) as f64, 16.0, fg);
                    }
                    if tile.chevron && tile.available {
                        glyphs.draw(ctx, "lucide:chevron-right", (x + tw - m.spacing_md - markhor_appkit::DISCLOSURE_CHEVRON as i32) as f64, cy as f64 - markhor_appkit::DISCLOSURE_CHEVRON / 2.0, markhor_appkit::DISCLOSURE_CHEVRON, sub);
                    }
                    let text_w = if tile.chevron {
                        (geo.text_w - m.spacing_md).max(1)
                    } else {
                        geo.text_w
                    };
                    // Name/state boxes from line heights,
                    // not fixed 26px halves (round-6).
                    let name_line = (m.font_size * m.line_height_factor).ceil();
                    markhor_render::draw_text_box_vcenter(ctx, (x + geo.text_x) as f64, cy as f64 - name_line - 2.0, text_w as f64, name_line + 2.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, fg, &tile.name, false);
                    if tile.available {
                        // R62: long states (SSID, focus name)
                        // wrap to the second line tile_h
                        // already reserves, never ellipsis.
                        markhor_render::draw_text_multiline(ctx, (x + geo.text_x) as f64, cy as f64 + 1.0, text_w as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, sub, &tile.state, 2, false);
                    } else {
                        // S7-001: the reason wraps over two lines
                        // instead of ellipsising mid-word.
                        markhor_render::draw_text_multiline(ctx, (x + geo.text_x) as f64, cy as f64 + 1.0, text_w as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, sub, &tile.state, 2, false);
                    }
                    // v0.0.213 slider track/fill/knob on the
                    // bottom inset (spacing_md both ends).
                    if let Some(pct) = tile.slider {
                        let track_x = x + m.spacing_md;
                        let track_w = tw - 2 * m.spacing_md;
                        let track_y = y + th - m.spacing_md - 6;
                        markhor_render::fill_rounded(ctx, track_x as f64, track_y as f64, track_w as f64, markhor_appkit::SLIDER_TRACK_H, markhor_appkit::SLIDER_TRACK_H / 2.0, fg.with_alpha(0.35));
                        let knob_x = slider_knob_x(pct, track_x, track_w);
                        if knob_x > track_x {
                            // Pair ink on the filled tile
                            // (white slider vanished on yellow).
                            let fill = if tile.on && tile.available {
                                fg
                            } else {
                                t.colors.c(&t.colors.accent)
                            };
                            markhor_render::fill_rounded(ctx, track_x as f64, track_y as f64, (knob_x - track_x) as f64, markhor_appkit::SLIDER_TRACK_H, markhor_appkit::SLIDER_TRACK_H / 2.0, fill);
                        }
                        markhor_appkit::draw_slider_knob(ctx, knob_x as f64,
                            (track_y + 3) as f64,
                            markhor_appkit::ControlState::default(), &m, &t);
                    }
                }
            }
        };
        if alpha < 0.999 || self.prev_alpha < 0.999 {
            self.scene.frame_present_changed(conn, win, w + 2 * mg, h + 2 * mg, &specs, painter, m.repaint_block_px);
        } else {
            self.scene.frame(conn, win, w + 2 * mg, h + 2 * mg, &specs, painter);
        }
        self.prev_alpha = alpha;
    }

    fn set_status(&mut self, msg: Option<String>) {
        self.status_at = msg.as_ref().map(|_| std::time::Instant::now());
        self.status = msg;
    }

    /// Batch B: tiles from SWR cache. Triggers a worker
    /// revalidate when stale; applies the cached set
    /// instantly (placeholder tiles stay until first land).
    fn refresh_tiles(&mut self) {
        self.tiles_cache.refresh_if_stale(build_tiles);
        // Apply the cache only over placeholder tiles;
        // otherwise poll_caches applies fresh fetches as
        // they land, and optimistic local state (dark/
        // focus/slider) is never overwritten by stale cache.
        let placeholder = self.tiles.iter().any(|t| t.state.starts_with("Loading"));
        if placeholder {
            if let Some(tiles) = self.tiles_cache.get() {
                let drag = self.drag;
                self.tiles = tiles.clone();
                if let Some((id, _, pct, _)) = drag {
                    for tile in self.tiles.iter_mut() {
                        if tile.id == id {
                            tile.slider = Some(pct);
                            tile.state = markhor_appkit::fmt_percent(pct as i64);
                        }
                    }
                }
            }
        }
    }

    /// Optimistic local tile state + async revalidate.
    fn set_tile_local(&mut self, id: &str, on: bool, state: &str) {
        for tile in self.tiles.iter_mut() {
            if tile.id == id {
                tile.on = on;
                tile.state = state.to_string();
            }
        }
        self.tiles_cache.invalidate();
        self.refresh_tiles();
    }

    fn invalidate_hw_caches(&mut self) {
        self.tiles_cache.invalidate();
        self.wifi_cache.invalidate();
        self.bt_cache.invalidate();
        self.refresh_tiles();
        if self.view != View::Tiles {
            self.refresh_list();
        }
    }

    /// Collect cache fetches + slider applies; redraw on
    /// change. Slider errors (incl. brightness permission
    /// reasons from hw_async) surface on the status line.
    fn poll_caches(&mut self) {
        let mut dirty = false;
        if self.tiles_cache.poll() {
            if let Some(tiles) = self.tiles_cache.get() {
                let drag = self.drag;
                self.tiles = tiles.clone();
                if let Some((id, _, pct, _)) = drag {
                    for tile in self.tiles.iter_mut() {
                        if tile.id == id {
                            tile.slider = Some(pct);
                            tile.state = markhor_appkit::fmt_percent(pct as i64);
                        }
                    }
                }
            }
            dirty = true;
        }
        if self.wifi_cache.poll() && self.view == View::Wifi {
            self.refresh_list();
            dirty = true;
        }
        if self.bt_cache.poll() && self.view == View::Bluetooth {
            self.refresh_list();
            dirty = true;
        }
        for (key, pct, res) in self.slider_applier.poll_results() {
            match res {
                Ok(msg) => {
                    cc_log(&format!("{}-slider", key),
                        &format!("pct={} applied {}", pct, msg));
                }
                Err(e) => {
                    cc_log(&format!("{}-slider", key),
                        &format!("pct={} error {}", pct, e));
                    self.set_status(Some(e));
                    dirty = true;
                }
            }
        }
        if dirty {
            self.draw();
        }
    }

    /// List data from SWR cache (Batch B): stale list shows
    /// instantly, worker revalidates, poll_caches swaps in.
    fn refresh_list(&mut self) {
        match self.view {
            View::Wifi => {
                self.wifi_cache.refresh_if_stale(fetch_wifi_nets);
                self.wifi_nets = self.wifi_cache.get().cloned().unwrap_or_default();
                let active = self.wifi_nets.iter().find(|n| n.active).map(|n| n.ssid.as_str());
                self.list_on = wifi_tile_state(active, self.wifi_nets.len()).0;
            }
            View::Bluetooth => {
                self.bt_cache.refresh_if_stale(fetch_bt_devs);
                let (devs, powered) = self.bt_cache.get().cloned().unwrap_or_default();
                self.bt_devs = devs;
                let connected = self.bt_devs.iter().find(|d| d.connected).map(|d| d.name.as_str());
                self.list_on = bt_tile_state(powered, connected, self.bt_devs.len()).0;
            }
            View::Focus => {
                self.list_on = !focus_mode().is_empty();
            }
            View::Tiles => {}
        }
        let len = self.list_len();
        if len == 0 {
            self.list_sel = -1;
            self.list_scroll = 0;
        } else {
            self.list_sel = self.list_sel.clamp(0, len as i32 - 1);
            self.list_scroll = self.list_scroll.min(len.saturating_sub(1));
        }
    }

    fn open_list(&mut self, view: View) {
        self.view = view;
        self.password = None;
        self.list_sel = 0;
        self.list_scroll = 0;
        self.set_status(None);
        self.refresh_list();
        cc_log("open-list", &format!("view={:?} rows={} on={}", view, self.list_len(), self.list_on));
        self.list_last_scroll = std::time::Instant::now();
        self.draw();
        // v0.0.224 scrollbar geometry for proof/RDP logs.
        if let Some(l) = self.list_layout_cur.clone() {
            let m = self.theme.metrics.clone();
            let panel_w = panel_width(&m);
            if let Some((tx, ty, th, thumb_y, thumb_h, max_off, _)) =
                list_scrollbar(&m, panel_w, &l, self.list_len(), self.list_scroll) {
                println!("CONTROL_SB_GEOM track_x={} track_y={} track_h={} thumb_y={} thumb_h={} max={} win_x={} win_y={} mg={}",
                    tx, ty, th, thumb_y, thumb_h, max_off,
                    self.win_x, self.win_y, self.mg);
            }
        }
    }

    fn back_to_tiles(&mut self) {
        self.view = View::Tiles;
        self.password = None;
        self.set_status(None);
        self.refresh_tiles();
        cc_log("back", "view=Tiles");
        self.draw();
    }

    /// Run a slow backend action (connect/pair/radio toggle)
    /// off-thread; the result lands via poll_pending, so the
    /// popup keeps painting and the status line narrates.
    fn run_async<F>(&mut self, tag: &str, detail: &str, busy_msg: &str, f: F)
    where
        F: FnOnce() -> Result<String, String> + Send + 'static,
    {
        if self.pending.is_some() {
            cc_log(tag, &format!("{} ignored-busy", detail));
            return;
        }
        cc_log(tag, &format!("{} start", detail));
        let (tx, rx) = std::sync::mpsc::channel();
        let tag_owned = tag.to_string();
        std::thread::spawn(move || {
            let res = f();
            let _ = tx.send((tag_owned, res));
        });
        self.pending = Some((rx, std::time::Instant::now(), tag.to_string()));
        self.set_status(Some(busy_msg.to_string()));
        self.draw();
    }

    fn poll_pending(&mut self) {
        let Some((rx, started, tag)) = &self.pending else { return };
        if pending_expired(tag, started.elapsed().as_millis() as u64) {
            let tag = tag.clone();
            self.pending = None;
            cc_log(&tag, "timeout: backend did not answer, UI freed");
            self.set_status(Some("That did not answer in time. Try again.".to_string()));
            self.invalidate_hw_caches();
            self.draw();
            return;
        }
        match rx.try_recv() {
            Ok((tag, res)) => {
                self.pending = None;
                match res {
                    Ok(msg) => {
                        cc_log(&tag, &format!("ok {}", msg));
                        self.set_status(if msg.trim().is_empty() { None } else { Some(msg) });
                    }
                    Err(e) => {
                        cc_log(&tag, &format!("error {}", e));
                        self.set_status(Some(e));
                    }
                }
                self.invalidate_hw_caches();
                self.theme.poll();
                self.draw();
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.pending = None;
                self.set_status(None);
                self.draw();
            }
        }
    }

    fn toggle_radio(&mut self, kind: &str, on: bool) {
        match kind {
            "wifi" => self.run_async(
                "wifi-toggle",
                &format!("on={}", on),
                if on { "Turning Wi-Fi on\u{2026}" } else { "Turning Wi-Fi off\u{2026}" },
                move || {
                    markhor_core::wifi_set_enabled(on)?;
                    verify_readback("Wi-Fi", on, readback_settle(on, wifi_readback))
                },
            ),
            _ => self.run_async(
                "bt-toggle",
                &format!("on={}", on),
                if on { "Turning Bluetooth on\u{2026}" } else { "Turning Bluetooth off\u{2026}" },
                move || {
                    markhor_core::bt_set_power(on)?;
                    verify_readback("Bluetooth", on, readback_settle(on, bt_readback))
                },
            ),
        }
    }

    fn activate_row(&mut self, idx: usize) {
        if self.pending.is_some() {
            return;
        }
        match self.view {
            View::Wifi => {
                let Some(net) = self.wifi_nets.get(idx) else { return };
                let (ssid, security, active) = (net.ssid.clone(), net.security.clone(), net.active);
                if active {
                    self.run_async("wifi-disconnect", &format!("ssid={}", ssid), "Disconnecting\u{2026}", || {
                        markhor_core::wifi_disconnect()
                    });
                } else if wifi_is_open(&security) {
                    let target = ssid.clone();
                    self.run_async(
                        "wifi-connect",
                        &format!("ssid={} open=true", ssid),
                        &format!("Connecting to {}\u{2026}", ssid),
                        move || markhor_core::wifi_connect(&target, None),
                    );
                } else {
                    cc_log("wifi-password-prompt", &format!("ssid={}", ssid));
                    self.password = Some((ssid, String::new()));
                    self.set_status(None);
                    self.draw();
                }
            }
            View::Bluetooth => {
                let Some(dev) = self.bt_devs.get(idx) else { return };
                let (name, mac, connected, paired) =
                    (dev.name.clone(), dev.mac.clone(), dev.connected, dev.paired);
                if connected {
                    let target = mac.clone();
                    self.run_async(
                        "bt-disconnect",
                        &format!("name={} mac={}", name, mac),
                        &format!("Disconnecting {}\u{2026}", name),
                        move || markhor_core::bt_disconnect(&target),
                    );
                } else if paired {
                    let target = mac.clone();
                    self.run_async(
                        "bt-connect",
                        &format!("name={} mac={}", name, mac),
                        &format!("Connecting to {}\u{2026}", name),
                        move || markhor_core::bt_connect(&target),
                    );
                } else {
                    let target = mac.clone();
                    self.run_async(
                        "bt-pair",
                        &format!("name={} mac={}", name, mac),
                        &format!("Pairing with {}\u{2026}", name),
                        move || match markhor_core::bt_pair(&target) {
                            Ok(_) => markhor_core::bt_connect(&target)
                                .map_err(|e| format!("Paired, but connecting failed: {}", e)),
                            Err(e) => Err(e),
                        },
                    );
                }
            }
            View::Focus => {
                // Row 0 = Off; rows 1.. = FOCUS_MODES in order.
                let mode = if idx == 0 { "" } else { markhor_core::FOCUS_MODES[idx - 1].0 };
                set_focus_mode(mode);
                self.list_on = !mode.is_empty();
                self.set_tile_local("focus", !mode.is_empty(),
                    if mode.is_empty() { "Off" } else { "On" });
                self.draw();
            }
            View::Tiles => {}
        }
    }

    fn submit_password(&mut self) {
        if let Some((ssid, pw)) = self.password.take() {
            // The password itself is never logged.
            let target = ssid.clone();
            self.run_async(
                "wifi-connect",
                &format!("ssid={} password=true", ssid),
                &format!("Connecting to {}\u{2026}", ssid),
                move || markhor_core::wifi_connect(&target, Some(&pw)),
            );
        }
    }

    /// Apply a slider position (Batch B): optimistic tile
    /// mirror instantly; backend apply coalesced latest-wins
    /// on the worker (sound = timed pactl, brightness =
    /// logind-first with honest error surface via
    /// poll_caches). No fork on the UI thread, no
    /// out-of-order applies during a drag.
    fn apply_slider(&mut self, id: &'static str, pct: i32, commit: bool) {
        let pct = pct.clamp(0, 100);
        if commit {
            cc_log(&format!("{}-slider", id), &format!("pct={} commit", pct));
        }
        self.slider_applier.submit(id, pct);
        for tile in self.tiles.iter_mut() {
            if tile.id == id {
                tile.slider = Some(pct);
                tile.state = markhor_appkit::fmt_percent(pct as i64);
                tile.on = pct > 0;
            }
        }
    }

    fn handle_tile_click(&mut self, tile: &Tile, x: i32) {
        if !tile.available {
            // R55: never a silent dead click (owner: can't
            // control there) — say why + where to fix it.
            cc_log("tile", &format!("id={} unavailable", tile.id));
            self.set_status(Some(format!("{}: {} \u{2014} see Settings > {}",
                tile.name, tile.state, tile.name)));
            self.draw();
            return;
        }
        // The disc zone toggles the radio/power; the rest of
        // the Wi-Fi/Bluetooth tile (body or chevron) opens
        // the list — the macOS split.
        let disc_right = tile.rect.0 + self.theme.metrics.card_padding + 32 + self.theme.metrics.spacing_sm;
        match tile.id {
            "wifi" if x < disc_right => self.toggle_radio("wifi", !tile.on),
            "wifi" => self.open_list(View::Wifi),
            "bluetooth" if x < disc_right => self.toggle_radio("bluetooth", !tile.on),
            "bluetooth" => self.open_list(View::Bluetooth),
            "focus" if x < disc_right => {
                let next = if focus_mode().is_empty() { "dnd" } else { "" };
                set_focus_mode(next);
                // Verify-readback: tile shows what persisted.
                let got = focus_mode();
                self.set_tile_local("focus", !got.is_empty(),
                    if got.is_empty() { "Off" } else { "On" });
                self.draw();
            }
            "focus" => self.open_list(View::Focus),
            "sound" => {
                // Muted state from the tile's cached state;
                // apply async timed (Batch B: was two sync
                // pactl forks + full build_tiles on click).
                let muted = tile.state.starts_with("Muted");
                self.run_async("sound-mute",
                    &format!("muted={}", !muted),
                    if muted { "Unmuting\u{2026}" } else { "Muting\u{2026}" },
                    move || markhor_appkit::hw_async::sound_set_mute(!muted));
            }
            _ => {
                let action = tile.action.clone();
                self.dispatch(&action);
            }
        }
    }

    /// v0.0.224 list scrollbar press (card coords):
    /// thumb drags, track pages/jumps per
    /// scrollbar_click, only while shown; never
    /// activates the row underneath.
    fn list_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        let m = self.theme.metrics.clone();
        if !markhor_appkit::scrollbar_shown(
            &m.scrollbar_visibility,
            self.list_sb_drag.is_some(),
            self.list_last_scroll.elapsed().as_millis()) {
            return false;
        }
        let Some(l) = self.list_layout_cur.clone() else { return false };
        let panel_w = panel_width(&m);
        let Some((track_x, track_y, track_h, thumb_y, thumb_h, max_off, page)) =
            list_scrollbar(&m, panel_w, &l, self.list_len(), self.list_scroll)
        else {
            return false;
        };
        if x < track_x - m.spacing_xs
            || x >= track_x + 6 + m.spacing_xs
            || y < track_y || y >= track_y + track_h {
            return false;
        }
        self.list_last_scroll = std::time::Instant::now();
        if y >= thumb_y && y < thumb_y + thumb_h {
            self.list_sb_drag = Some((
                y - thumb_y, track_y, track_h, thumb_h, max_off));
            println!("CONTROL_SB_DRAG_BEGIN offset={} max={} grab={} thumb_y={} thumb_h={} track_x={} track_y={} track_h={}",
                self.list_scroll, max_off, y - thumb_y,
                thumb_y, thumb_h, track_x, track_y, track_h);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, track_y, track_h, self.list_scroll as i32, max_off, page,
                m.scrollbar_click == "position");
            self.list_scroll = next.max(0) as usize;
            println!("CONTROL_SB_TRACK offset={} max={}", self.list_scroll, max_off);
            self.draw();
        }
        true
    }

    fn handle_list_click(&mut self, x: i32, y: i32) {
        if in_rect(x, y, self.hit_back) {
            self.back_to_tiles();
            return;
        }
        if in_rect(x, y, self.hit_toggle) {
            if self.view == View::Focus {
                set_focus_mode(if self.list_on { "" } else { "dnd" });
                self.refresh_list();
                let on = !focus_mode().is_empty();
                self.set_tile_local("focus", on, if on { "On" } else { "Off" });
                self.draw();
            } else {
                let kind = if self.view == View::Wifi { "wifi" } else { "bluetooth" };
                self.toggle_radio(kind, !self.list_on);
            }
            return;
        }
        if self.password.is_some() {
            if in_rect(x, y, self.hit_pw_connect) {
                self.submit_password();
                return;
            }
            if in_rect(x, y, self.hit_pw_cancel) {
                cc_log("wifi-password-cancel", "");
                self.password = None;
                self.draw();
                return;
            }
        }
        let Some(l) = self.list_layout_cur.clone() else { return };
        if y >= l.rows_y {
            let vi = ((y - l.rows_y) / l.row_h.max(1)) as usize;
            if vi < l.visible {
                let idx = self.list_scroll + vi;
                if idx < self.list_len() {
                    self.list_sel = idx as i32;
                    self.activate_row(idx);
                }
            }
        }
    }

    /// One key press. Returns false only for Escape on the
    /// tile grid, which the caller turns into a dismiss;
    /// Escape in a list/password prompt steps back instead.
    fn handle_key(&mut self, detail: u8, state: u16) -> bool {
        // v0.0.224: keysym decode (RDP layouts).
        let key = match &self.keymap {
            Some(km) => km.decode(detail, state),
            None => markhor_appkit::decode_key(detail, state),
        };
        if key == Some(markhor_appkit::Key::Escape) {
            // Escape
            if self.password.is_some() {
                cc_log("wifi-password-cancel", "via=escape");
                self.password = None;
                self.draw();
                return true;
            }
            if self.view != View::Tiles {
                self.back_to_tiles();
                return true;
            }
            return false;
        }
        if self.password.is_some() {
            match key {
                Some(markhor_appkit::Key::Enter) => self.submit_password(),
                Some(markhor_appkit::Key::Backspace) => {
                    // BackSpace
                    if let Some((_, pw)) = &mut self.password {
                        pw.pop();
                    }
                    self.draw();
                }
                _ => {
                    if let Some(ch) = self.key_char(detail, state) {
                        if let Some((_, pw)) = &mut self.password {
                            if pw.chars().count() < 128 {
                                pw.push(ch);
                            }
                        }
                        self.draw();
                    }
                }
            }
            return true;
        }
        if self.view != View::Tiles {
            let len = self.list_len() as i32;
            match key {
                Some(markhor_appkit::Key::Up | markhor_appkit::Key::Down) if len > 0 => {
                    let step = if key == Some(markhor_appkit::Key::Down) { 1 } else { -1 };
                    self.list_sel = (self.list_sel + step).clamp(0, len - 1);
                    let visible = self.list_layout_cur.as_ref().map(|l| l.visible).unwrap_or(8);
                    if (self.list_sel as usize) < self.list_scroll {
                        self.list_scroll = self.list_sel as usize;
                    } else if self.list_sel as usize >= self.list_scroll + visible {
                        self.list_scroll = self.list_sel as usize + 1 - visible;
                    }
                    self.draw();
                }
                Some(markhor_appkit::Key::Enter) if self.list_sel >= 0 => self.activate_row(self.list_sel as usize),
                _ => {}
            }
            return true;
        }
        // S7-011: tile-grid keyboard (was a no-op — Esc and the
        // mouse were the only ways through Control Hub).
        // Arrows move in the 2-column grid, Tab wraps, Enter/
        // Space activates like a body click, and Left/Right on
        // a slider tile adjust it (Tab/Up/Down move on).
        use markhor_appkit::Key;
        let n = self.tiles.len();
        let slider_tile = self.tiles.get(self.tile_sel.max(0) as usize)
            .filter(|t| self.tile_sel >= 0 && t.available && t.slider.is_some())
            .map(|t| (t.id, t.slider.unwrap()));
        match key {
            Some(Key::Left | Key::Right) if slider_tile.is_some() => {
                let (id, pct) = slider_tile.unwrap();
                let next = (pct + if key == Some(Key::Right) { 5 } else { -5 }).clamp(0, 100);
                self.apply_slider(id, next, true);
                println!("CONTROL_KEY slider={} pct={}", id, next);
                self.draw();
            }
            Some(Key::Left) => self.tile_sel = tile_move(self.tile_sel, n, -1, 0),
            Some(Key::Right) => self.tile_sel = tile_move(self.tile_sel, n, 1, 0),
            Some(Key::Up) => self.tile_sel = tile_move(self.tile_sel, n, 0, -1),
            Some(Key::Down) => self.tile_sel = tile_move(self.tile_sel, n, 0, 1),
            Some(Key::Tab) if n > 0 => {
                let back = state & 1 != 0; // Shift-Tab
                self.tile_sel = if self.tile_sel < 0 { 0 }
                    else { (self.tile_sel + if back { -1 } else { 1 }).rem_euclid(n as i32) };
            }
            Some(Key::Enter) | Some(Key::Char(' ')) if self.tile_sel >= 0 => {
                if let Some(tile) = self.tiles.get(self.tile_sel as usize).cloned() {
                    println!("CONTROL_KEY activate={}", tile.id);
                    // Body click (right of the disc): Wi-Fi/BT
                    // open their list, toggles toggle.
                    let x = tile.rect.0 + tile.rect.2 - 1;
                    self.handle_tile_click(&tile, x);
                }
                return true;
            }
            _ => return true,
        }
        if self.tile_sel >= 0 {
            println!("CONTROL_KEY sel={} id={}", self.tile_sel,
                self.tiles.get(self.tile_sel as usize).map(|t| t.id).unwrap_or(""));
        }
        self.draw();
        true
    }

    /// Typed character for a key press, via the server's
    /// keyboard mapping (shift level + Caps Lock honoured,
    /// so password symbols type correctly on any layout).
    fn key_char(&self, detail: u8, state: u16) -> Option<char> {
        use x11rb::protocol::xproto::ConnectionExt as _;
        let setup = self.conn.setup().clone();
        let shift = state & 1 != 0;
        let caps = state & 2 != 0;
        let ks = self
            .conn
            .get_keyboard_mapping(setup.min_keycode, setup.max_keycode - setup.min_keycode + 1)
            .ok()
            .and_then(|c| c.reply().ok())
            .and_then(|rep| {
                let per = rep.keysyms_per_keycode as usize;
                if per == 0 {
                    return None;
                }
                let idx = (detail as usize).saturating_sub(setup.min_keycode as usize);
                let level = if shift && per > 1 { 1 } else { 0 };
                rep.keysyms.get(idx * per + level).map(|k| *k as u32)
            })
            .unwrap_or(0);
        let ch = keysym_to_char(ks)?;
        Some(if caps && ch.is_ascii_alphabetic() {
            if ch.is_ascii_lowercase() {
                ch.to_ascii_uppercase()
            } else {
                ch.to_ascii_lowercase()
            }
        } else {
            ch
        })
    }

    fn dispatch(&mut self, action: &str) {
        match action {
            "dark" => {
                let cur_theme = markhor_theme::Theme::load();
                let next = dark_next_mode(cur_theme.resolved_mode());
                let _ = markhor_theme::Theme::set_mode(next);
                let got = markhor_theme::Theme::load().mode;
                cc_log("dark-mode", &format!("on={} readback={}", next == "dark", got));
                self.set_tile_local("dark", got == "dark",
                    if got == "dark" { "On" } else { "Off" });
            }
            "dnd" => {
                let next = if focus_mode().is_empty() { "dnd" } else { "" };
                set_focus_mode(next);
            }
            "stage" => {
                let cur = markhor_core::read_toml_json(&markhor_core::config_file("wm.toml"))
                    .get("stage_manager").and_then(|b| b.as_bool()).unwrap_or(false);
                let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "stage-manager", "on": !cur}));
                cc_log("stage-manager", &format!("on={}", !cur));
            }
            "night" => {
                let on = !night_mode_on();
                cc_log("night-mode", &format!("on={}", on));
                // xrandr forks run on the worker (Batch B).
                self.run_async("night-mode", &format!("on={}", on),
                    "Night Mode\u{2026}",
                    move || {
                        let applied = set_night_mode(on);
                        if !applied {
                            return Err("Night Mode could not change                                 the display gamma (xrandr unavailable                                 or no connected output).".into());
                        }
                        verify_readback("Night Mode", on, Some(night_mode_on()))
                    });
                return;
            }
            _ => {}
        }
        self.set_status(None);
        self.tiles_cache.invalidate();
        self.refresh_tiles();
        self.theme.poll();
        self.draw();
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(|s| s.as_str()) != Some("gui") {
        // Probe report mode.
        println!(
            "{}",
            serde_json::to_string_pretty(&markhor_core::probe::all()).unwrap_or_default()
        );
        return;
    }
    // If a Control Hub is already running, ask it to toggle and exit.
    if markhor_ipc::call("control", &serde_json::json!({"cmd": "toggle"})).is_ok() {
        return;
    }
    let (conn, screen) = match markhor_x11::connect() {
        Ok(v) => v,
        Err(e) => {
            markhor_core::log("markhor-control", &format!("connect failed: {}", e));
            std::process::exit(1);
        }
    };
    let root = markhor_x11::root(&conn, screen);
    let atoms = markhor_x11::Atoms::load(&conn).expect("atoms");
    let (visual, colormap) = markhor_x11::argb_visual(&conn, screen).expect("ARGB visual");
    let theme = LiveTheme::new();
    let (sw, _) = markhor_x11::screen_size(&conn, screen);
    // Batch B: placeholder tiles instantly; the first real
    // fetch lands via poll_caches (was: synchronous
    // build_tiles before the window could even map).
    let tiles0 = placeholder_tiles();
    let panel_h0 = cc_geometry(&theme.metrics, panel_width(&theme.metrics), tiles0.len()).panel_h;
    let win_x = sw as i32 - panel_width(&theme.metrics)
        - markhor_appkit::hw_async::spacing::MD;
    let win_y = theme.metrics.panel_height
        + markhor_appkit::hw_async::spacing::SM;
    let mg = markhor_render::popup_margin_live(&theme.metrics, markhor_x11::comp_off(&conn, root));
    let _ = conn.change_window_attributes(root, &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE));
    // v0.0.151: comp-off (mg == 0, shaped card) the map-before-
    // first-present frame fills with the theme surface, never
    // transparent-black (measured 13% black spike on open).
    let win = markhor_x11::create_argb_window_bg(
        &conn,
        screen,
        root,
        (win_x - mg) as i16,
        (win_y - mg) as i16,
        (panel_width(&theme.metrics) + 2 * mg) as u16,
        (panel_h0 + 2 * mg) as u16,
        visual,
        colormap,
        EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION | EventMask::EXPOSURE | EventMask::KEY_PRESS,
        true,
        if mg == 0 { 0xff00_0000 | theme.theme.colors.surface_pixel() } else { 0 },
    )
    .expect("control window");
    markhor_x11::set_str_property(&conn, win, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), "markhor-control");
    let _ = conn.map_window(win);
    conn.flush().unwrap();

    let visible = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let toggle_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    // Wake pipe (perf 2026-12-23): toggle IPC cuts the idle
    // socket wait short.
    let wake_pipe = markhor_x11::WakePipe::new();
    {
        let toggle_flag = toggle_flag.clone();
        let waker = wake_pipe.as_ref().map(|p| p.waker());
        markhor_ipc::serve_background("control", move |req| {
            if req.get("cmd").and_then(|c| c.as_str()) == Some("toggle") {
                toggle_flag.store(true, std::sync::atomic::Ordering::SeqCst);
                if let Some(w) = waker { w.wake(); }
                serde_json::json!({"ok": true})
            } else {
                serde_json::json!({"ok": false})
            }
        });
    }

    let epoch_atom = markhor_x11::popup_epoch_atom(&conn);
    let mut control = Control {
        conn,
        screen,
        root,
        atoms,
        win,
        win_x,
        win_y,
        mg,
        epoch: 0,
        epoch_atom,
        grabbed: false,
        icons: markhor_render::IconCache::new(&theme.theme.icon_theme.clone()),
        glyphs: markhor_render::GlyphCache::new(),
        theme,
        tiles: tiles0,
        view: View::Tiles,
        wifi_nets: Vec::new(),
        bt_devs: Vec::new(),
        list_on: false,
        list_sel: -1,
        list_scroll: 0,
        list_sb_drag: None,
        list_last_scroll: std::time::Instant::now(),
        keymap: None,
        password: None,
        status: None,
        status_at: None,
        pending: None,
        tiles_cache: markhor_appkit::hw_async::Swr::new(
            std::time::Duration::from_secs(8), std::time::Duration::from_secs(8)),
        wifi_cache: markhor_appkit::hw_async::Swr::new(
            std::time::Duration::from_secs(10), std::time::Duration::from_secs(8)),
        bt_cache: markhor_appkit::hw_async::Swr::new(
            std::time::Duration::from_secs(10), std::time::Duration::from_secs(8)),
        slider_applier: markhor_appkit::hw_async::LatestWins::new(
            std::time::Duration::from_millis(40),
            |key, pct| match key {
                "sound" => markhor_appkit::hw_async::sound_set_volume(pct),
                "brightness" => markhor_appkit::hw_async::brightness_set(pct),
                _ => Err(format!("unknown slider {}", key)),
            }),
        drag: None,
        panel_h_cur: 0,
        hit_back: (0, 0, 0, 0),
        hit_toggle: (0, 0, 0, 0),
        hit_pw_connect: (0, 0, 0, 0),
        hit_pw_cancel: (0, 0, 0, 0),
        slider_rects: Vec::new(),
        list_layout_cur: None,
        bg: None,
        entrance: None,
        scene: markhor_render::scene::Scene::new(),
        bg_gen: 0,
        prev_alpha: 1.0,
        exposes: 0,
        shaped_key: (-1, 0, 0),
        geo_logged: (0, 0, 0),
        tile_sel: -1,
    };
    // Initial frost snapshot (the panel starts visible).
    // r300fix batch3: region capture only (was full-screen
    // GetImage+blur on the UI thread before map = hang).
    control.bg = markhor_render::frosted_background_region(
        &control.conn,
        control.screen,
        control.root,
        &control.atoms,
        control.theme.metrics.blur_divisor,
        control.win_x,
        control.win_y,
        panel_width(&control.theme.metrics),
        cc_geometry(&control.theme.metrics, panel_width(&control.theme.metrics), control.tiles.len()).panel_h,
    );
    let entrance = Entrance::new_perf(&control.theme.metrics, markhor_theme::MotionKind::ControlHub, control.theme.metrics.reduced_performance(markhor_x11::comp_off(&control.conn, control.root)));
    println!("ENTRANCE kind=control-center dur_ms={}", entrance.duration_ms());
    control.entrance = Some(entrance);
    control.refresh_tiles();
    control.draw();
    // The process starts mapped (the panel button launches it):
    // that first show is a popup opening like any other (P8).
    control.epoch = markhor_x11::bump_popup_epoch(&control.conn, control.root, &control.atoms);
    control.grabbed = markhor_x11::grab_popup_pointer(&control.conn, control.win);
    if control.grabbed {
        control.keymap = markhor_appkit::Keymap::load(&control.conn);
        let _ = control.conn.grab_keyboard(false, control.win, Time::CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC);
    }
    println!("CONTROL_READY");
    markhor_core::log("markhor-control", "CONTROL_READY");

    loop {
        if toggle_flag.swap(false, std::sync::atomic::Ordering::SeqCst) {
            if visible.load(std::sync::atomic::Ordering::SeqCst) {
                if control.grabbed {
                    control.grabbed = false;
                    markhor_x11::ungrab_popup_pointer(&control.conn);
                    let _ = control.conn.ungrab_keyboard(Time::CURRENT_TIME);
                }
                let _ = control.conn.unmap_window(control.win);
                control.entrance = None;
                control.drag = None;
                control.password = None;
                visible.store(false, std::sync::atomic::Ordering::SeqCst);
            } else {
                // Refresh the frost snapshot before mapping so the
                // backdrop matches the desktop as it is NOW.
                // Region-only capture (r300fix batch3 hang fix).
                let open_t0 = std::time::Instant::now();
                control.bg = markhor_render::frosted_background_region(
                    &control.conn,
                    control.screen,
                    control.root,
                    &control.atoms,
                    control.theme.metrics.blur_divisor,
                    control.win_x,
                    control.win_y,
                    panel_width(&control.theme.metrics),
                    cc_geometry(&control.theme.metrics, panel_width(&control.theme.metrics), control.tiles.len()).panel_h,
                );
                println!("CONTROL_OPEN frost_ms={}", open_t0.elapsed().as_millis());
                // Item P1: the margin follows the CURRENT comp
                // state — resize/reposition the window when it
                // changed since the window was created.
                let mg_now = markhor_render::popup_margin_live(&control.theme.metrics, markhor_x11::comp_off(&control.conn, control.root));
                if mg_now != control.mg {
                    control.mg = mg_now;
                    let cw = panel_width(&control.theme.metrics);
                    let _ = control.conn.configure_window(
                        control.win,
                        &ConfigureWindowAux::new()
                            .x((control.win_x - mg_now) as i32)
                            .y((control.win_y - mg_now) as i32)
                            .width((cw + 2 * mg_now) as u32)
                            .height((cc_geometry(&control.theme.metrics, cw, control.tiles.len()).panel_h + 2 * mg_now) as u32),
                    );
                }
                control.bg_gen = control.bg_gen.wrapping_add(1);
                control.scene.invalidate_present();
                control.exposes = 0;
                // v0.0.151: refresh the surface background pixel
                // (theme may have changed while hidden) before
                // mapping, comp-off shaped-card path only.
                if mg_now == 0 {
                    markhor_x11::set_background_pixel(
                        &control.conn,
                        control.win,
                        0xff00_0000 | control.theme.theme.colors.surface_pixel(),
                    );
                }
                let _ = control.conn.map_window(control.win);
                visible.store(true, std::sync::atomic::Ordering::SeqCst);
                // Every open starts on the tile grid with
                // fresh real state (v0.0.213).
                control.view = View::Tiles;
                control.password = None;
                control.set_status(None);
                control.refresh_tiles();
                let entrance = Entrance::new_perf(&control.theme.metrics, markhor_theme::MotionKind::ControlHub, control.theme.metrics.reduced_performance(markhor_x11::comp_off(&control.conn, control.root)));
                println!("ENTRANCE kind=control-center dur_ms={}", entrance.duration_ms());
                control.entrance = Some(entrance);
                control.draw();
                // Item P8: opening closes every other popup, and
                // the pointer grab makes an outside click ours.
                control.epoch = markhor_x11::bump_popup_epoch(&control.conn, control.root, &control.atoms);
                control.grabbed = markhor_x11::grab_popup_pointer(&control.conn, control.win);
                if control.grabbed {
                    control.keymap = markhor_appkit::Keymap::load(&control.conn);
        let _ = control.conn.grab_keyboard(false, control.win, Time::CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC);
                }
            }
            let _ = control.conn.flush();
        }
        // v0.0.213: land async backend results and expire
        // the transient status line (never while an action
        // is still in flight).
        control.poll_pending();
        if visible.load(std::sync::atomic::Ordering::SeqCst) {
            control.poll_caches();
        }
        if control.pending.is_none()
            && control.status_at.map(|at| at.elapsed() > std::time::Duration::from_secs(6)).unwrap_or(false)
        {
            control.set_status(None);
            if visible.load(std::sync::atomic::Ordering::SeqCst) {
                control.draw();
            }
        }
        if control.theme.poll() {
            control.icons.set_theme(&control.theme.theme.icon_theme.clone());
            control.draw();
        }
        // v0.0.19 entrance tick.
        let animating = visible.load(std::sync::atomic::Ordering::SeqCst)
            && entrance_active(control.entrance.as_ref(), &control.theme.metrics);
        if animating {
            control.draw();
        }
        let event = match control.conn.poll_for_event() {
            Ok(Some(e)) => e,
            Ok(None) => {
                // Hidden: only theme/status-expiry polls, so
                // 250 ms; visible idle 100 ms for async
                // backend results. Input/IPC wake instantly.
                let wait = if animating {
                    control.theme.metrics.frame_interval_ms(control.theme.metrics.reduced_performance(markhor_x11::comp_off(&control.conn, control.root)))
                } else if visible.load(std::sync::atomic::Ordering::SeqCst) {
                    100
                } else {
                    250
                };
                let extra: &[i32] = match &wake_pipe {
                    Some(p) => &[p.read_fd()],
                    None => &[],
                };
                markhor_x11::wait_readable_fds(&control.conn, extra, wait);
                if let Some(p) = &wake_pipe { p.drain(); }
                continue;
            }
            Err(_) => break,
        };
        match event {
            Event::Expose(e) => {
                if e.count > 0 { continue; } // coalesce shape-expose burst (v0.0.53)
                if e.window == control.win {
                    if control.exposes > 0 {
                        control.scene.invalidate_present();
                    }
                    control.exposes += 1;
                    control.draw();
                }
            }
            Event::PropertyNotify(e) => {
                // Item P8: another shell popup opened — close.
                if e.atom == control.epoch_atom
                    && visible.load(std::sync::atomic::Ordering::SeqCst)
                    && markhor_x11::popup_epoch(&control.conn, control.root) != control.epoch
                {
                    toggle_flag.store(true, std::sync::atomic::Ordering::SeqCst);
                    println!("CONTROL_EPOCH_CLOSE");
                }
            }
            Event::KeyPress(e) => {
                // v0.0.213: password typing, list navigation,
                // and Escape steps back (prompt -> list ->
                // dismiss) instead of always closing.
                if visible.load(std::sync::atomic::Ordering::SeqCst)
                    && !control.handle_key(e.detail, u16::from(e.state))
                {
                    toggle_flag.store(true, std::sync::atomic::Ordering::SeqCst);
                }
            }
            Event::ButtonPress(e) => {
                // Item P8: while grabbed, presses anywhere reach
                // us; a press outside the window dismisses
                // (consumed) instead of hitting a tile.
                if control.grabbed {
                    let (rx, ry) = (e.root_x as i32, e.root_y as i32);
                    let cw = panel_width(&control.theme.metrics);
                    let (wx, wy) = (control.win_x - control.mg, control.win_y - control.mg);
                    let card_h = if control.panel_h_cur > 0 {
                        control.panel_h_cur
                    } else {
                        cc_geometry(&control.theme.metrics, cw, control.tiles.len()).panel_h
                    };
                    let (ww, wh) = (cw + 2 * control.mg, card_h + 2 * control.mg);
                    if rx < wx || rx >= wx + ww || ry < wy || ry >= wy + wh {
                        toggle_flag.store(true, std::sync::atomic::Ordering::SeqCst);
                        let _ = control.conn.flush();
                        continue;
                    }
                }
                let (x, y) = (e.event_x as i32 - control.mg, e.event_y as i32 - control.mg);
                if e.detail == 4 || e.detail == 5 {
                    // Wheel: scroll the list, or nudge a
                    // slider tile by 5 (v0.0.213).
                    let dir = if e.detail == 4 { -1 } else { 1 };
                    // R10: list scroll honours scroll-direction;
                    // slider nudge keeps wheel-up = raise.
                    let list_dir = markhor_appkit::wheel_delta(e.detail, 1.0, control.theme.metrics.scroll_factor());
                    if control.view != View::Tiles {
                        let visible_rows = control.list_layout_cur.as_ref().map(|l| l.visible).unwrap_or(8);
                        let max_scroll = control.list_len().saturating_sub(visible_rows);
                        let next = (control.list_scroll as i32 + list_dir).clamp(0, max_scroll as i32) as usize;
                        if next != control.list_scroll {
                            control.list_scroll = next;
                            control.list_last_scroll = std::time::Instant::now();
                            println!("CONTROL_SCROLL offset={} max={}", next, max_scroll);
                            control.draw();
                        }
                    } else if let Some(tile) = control
                        .tiles
                        .iter()
                        .find(|t| t.slider.is_some() && in_rect(x, y, t.rect))
                        .cloned()
                    {
                        let pct = (tile.slider.unwrap_or(0) - dir * 5).clamp(0, 100);
                        control.apply_slider(tile.id, pct, true);
                        control.draw();
                    }
                } else if e.detail == 1 {
                    if control.view != View::Tiles
                        && control.list_scrollbar_press(x, y) {
                        // v0.0.224 thumb/track consumed.
                    } else if control.view != View::Tiles {
                        control.handle_list_click(x, y);
                    } else if let Some((id, track)) = control
                        .slider_rects
                        .iter()
                        .find(|(_, r)| {
                            let grow = control.theme.metrics.spacing_sm;
                            in_rect(x, y, (r.0 - grow, r.1 - grow, r.2 + 2 * grow, r.3 + 2 * grow))
                        })
                        .copied()
                    {
                        // Slider press: jump to the pointer and
                        // start the drag (motion/release below).
                        let pct = slider_pct_at(x, track.0, track.2);
                        control.drag = Some((id, track, pct, std::time::Instant::now()));
                        control.apply_slider(id, pct, false);
                        control.draw();
                    } else if let Some(tile) = control
                        .tiles
                        .iter()
                        .find(|t| in_rect(x, y, t.rect))
                        .cloned()
                    {
                        control.handle_tile_click(&tile, x);
                    }
                }
            }
            Event::MotionNotify(e) => {
                let (x, y) = (e.event_x as i32 - control.mg, e.event_y as i32 - control.mg);
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = control.list_sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        y, grab, track_y, track_h, thumb_h, max_off);
                    control.list_last_scroll = std::time::Instant::now();
                    if next.max(0) as usize != control.list_scroll {
                        control.list_scroll = next.max(0) as usize;
                        println!("CONTROL_SB_DRAG offset={} max={}", control.list_scroll, max_off);
                        control.draw();
                    }
                } else if let Some((id, track, last_pct, last_apply)) = control.drag {
                    let pct = slider_pct_at(x, track.0, track.2);
                    if pct != last_pct {
                        // Apply live but throttled: a backend
                        // call per motion event would spawn a
                        // process per pixel.
                        if last_apply.elapsed() >= std::time::Duration::from_millis(50) {
                            control.apply_slider(id, pct, false);
                            control.drag = Some((id, track, pct, std::time::Instant::now()));
                        } else {
                            // Mirror locally; the release (or
                            // the next throttled motion) applies.
                            for tile in control.tiles.iter_mut() {
                                if tile.id == id {
                                    tile.slider = Some(pct);
                                    tile.state = markhor_appkit::fmt_percent(pct as i64);
                                    tile.on = pct > 0;
                                }
                            }
                            control.drag = Some((id, track, pct, last_apply));
                        }
                        control.draw();
                    }
                } else if control.view != View::Tiles {
                    // Hover selects the row (keyboard and
                    // pointer share one selection).
                    if let Some(l) = control.list_layout_cur.clone() {
                        if y >= l.rows_y {
                            let vi = ((y - l.rows_y) / l.row_h.max(1)) as usize;
                            if vi < l.visible {
                                let idx = control.list_scroll + vi;
                                if idx < control.list_len() && control.list_sel != idx as i32 {
                                    control.list_sel = idx as i32;
                                    control.draw();
                                }
                            }
                        }
                    }
                }
            }
            Event::ButtonRelease(e) => {
                if e.detail == 1 {
                    if let Some((_, _, _, _, max_off)) = control.list_sb_drag.take() {
                        control.list_last_scroll = std::time::Instant::now();
                        println!("CONTROL_SB_DRAG_END offset={} max={}", control.list_scroll, max_off);
                        control.draw();
                    }
                    if let Some((id, _, pct, _)) = control.drag.take() {
                        // Commit the exact release position and
                        // re-read the real state.
                        control.apply_slider(id, pct, true);
                        control.refresh_tiles();
                        control.draw();
                    }
                }
            }
            _ => {}
        }
        let _ = control.conn.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audit_20261220_reasons_and_tile_keys() {
        assert_eq!(short_reason("wifi", "no wireless interface in /proc/net/wireless or /sys/class/net"), "No Wi-Fi");
        assert_eq!(short_reason("sound", "No audio device shared with this session"), "No audio");
        assert_eq!(short_reason("brightness", "no backlight device in /sys/class/backlight"), "No backlight");
        assert_eq!(short_reason("wifi", "something else"), "something else");
        // 7 tiles, 2 columns
        assert_eq!(tile_move(-1, 7, 1, 0), 0);
        assert_eq!(tile_move(0, 7, 1, 0), 1);
        assert_eq!(tile_move(1, 7, 1, 0), 1); // edge clamp
        assert_eq!(tile_move(0, 7, 0, 1), 2);
        assert_eq!(tile_move(5, 7, 0, 1), 6); // last row has one tile
        assert_eq!(tile_move(6, 7, 0, 1), 6);
        assert_eq!(tile_move(0, 0, 1, 0), -1);
    }

    #[test]
    fn placeholder_tiles_and_spacing_scale() {
        // Batch B: first open renders instantly — full
        // module set, Loading states, sliders present at
        // last-known (or absent), never a blank/frozen hub.
        let tiles = placeholder_tiles();
        assert!(!tiles.is_empty());
        assert!(tiles.iter().all(|t| t.state.starts_with("Loading")));
        assert!(tiles.iter().any(|t| t.id == "wifi" && t.chevron));
        // Geometry gaps are on the one spacing scale.
        let m = markhor_theme::Metrics::default();
        let g = cc_geometry(&m, m.control_panel_width, 8);
        for v in [g.pad, g.gap] {
            assert!(markhor_appkit::hw_async::spacing::is_on_scale(v), "{}", v);
        }
        let l = list_layout(&m, 384, 3, false, false);
        assert!(markhor_appkit::hw_async::spacing::is_on_scale(m.spacing_sm));
        assert!(l.panel_h > l.rows_y);
    }

    #[test]
    fn cc_geometry_token_padding() {
        // Phase 6 §3.5: panel 320 wide, 7 tiles.
        // pad=card_padding=16, gap=cc_gap=12 (was
        // invented 14), tile 138x68, panel h=340,
        // disc centre 32, text x=60 w=66 ending
        // spacing_md=12 before the tile edge.
        let m = markhor_theme::Metrics::default();
        let g = cc_geometry(&m, m.control_panel_width, 7);
        assert_eq!((g.pad, g.gap, g.tile_w, g.tile_h, g.panel_h), (16, 12, 138, 68, 340));
        assert_eq!((g.disc_cx, g.text_x, g.text_w), (32, 60, 66));
        assert_eq!(g.tile_w - g.text_x - g.text_w, m.spacing_md);
        // Bottom pad equals top pad; right pad too.
        assert_eq!(g.panel_h - (g.pad + 4 * g.tile_h + 3 * g.gap), g.pad);
        assert_eq!(320 - (g.pad + 2 * g.tile_w + g.gap), g.pad);
        // Narrow panel token still yields positive text.
        let n = cc_geometry(&m, 280, 7);
        assert!(n.text_w > 0 && n.tile_w > n.text_x);
        // 2026-12-30: effective width floors at 360 so tile
        // labels fit (text_w 86 >= "Bluetooth" at tile font);
        // a wider user token still wins.
        assert_eq!(panel_width(&m), 396); // R62
        assert_eq!(cc_geometry(&m, panel_width(&m), 8).text_w, 104);
        let mut wide = m.clone();
        wide.control_panel_width = 420;
        assert_eq!(panel_width(&wide), 420);
        // Round-6 font_size 20: panel floor grows so
        // labels fit whole; tile holds name+2 state lines.
        let mut big = m.clone();
        big.font_size = 20.0;
        big.small_font_size = 18.0;
        big.card_padding = 21;
        assert_eq!(panel_width(&big), 558); // R62 floor+36
        let g = cc_geometry(&big, panel_width(&big), 8);
        assert!(g.text_w >= 150, "text_w {}", g.text_w);
        let need = (20.0f64 * big.line_height_factor).ceil() as i32
            + 2 * (18.0f64 * big.line_height_factor).ceil() as i32;
        assert!(g.tile_h >= need, "tile_h {} need {need}", g.tile_h);
    }

    #[test]
    fn slider_math_endpoints_and_clamp() {
        // Track x=28 w=145 (a 169px tile, spacing_md insets).
        assert_eq!(slider_pct_at(28, 28, 145), 0);
        assert_eq!(slider_pct_at(173, 28, 145), 100);
        assert_eq!(slider_pct_at(100, 28, 145), 50);
        assert_eq!(slider_pct_at(-50, 28, 145), 0);
        assert_eq!(slider_pct_at(999, 28, 145), 100);
        assert_eq!(slider_pct_at(10, 28, 0), 0);
        assert_eq!(slider_knob_x(0, 28, 145), 36); // R55 contained
        assert_eq!(slider_knob_x(100, 28, 145), 165);
        assert_eq!(slider_knob_x(50, 28, 145), 101);
        assert_eq!(slider_knob_x(150, 28, 145), 165);
        // Round trip is stable within one percent.
        for pct in [0, 10, 33, 50, 77, 100] {
            let back = slider_pct_at(slider_knob_x(pct, 28, 145), 28, 145);
            assert!((back - pct).abs() <= 1, "pct={} back={}", pct, back);
        }
    }

    #[test]
    fn tile_state_from_real_data() {
        assert_eq!(wifi_tile_state(Some("HomeNet"), 4), (true, "HomeNet".to_string()));
        assert_eq!(wifi_tile_state(None, 4), (true, "Not connected".to_string()));
        assert_eq!(wifi_tile_state(None, 0), (false, "Off".to_string()));
        assert_eq!(bt_tile_state(Some(true), Some("AirPods"), 2), (true, "AirPods".to_string()));
        assert_eq!(bt_tile_state(Some(true), None, 0), (true, "On".to_string()));
        assert_eq!(bt_tile_state(Some(false), None, 2), (false, "Off".to_string()));
        assert_eq!(bt_tile_state(None, None, 0), (false, "Host-managed".to_string()));
        assert_eq!(sound_tile_state(42, false), (true, "42%".to_string()));
        assert_eq!(sound_tile_state(42, true).0, false);
        assert!(sound_tile_state(42, true).1.contains("42%"));
        assert_eq!(sound_tile_state(0, false), (false, "0%".to_string()));
        // R143: Auto resolved dark reads On and toggles to Light.
        assert_eq!(dark_tile_state("auto", "dark").0, true);
        assert!(dark_tile_state("auto", "dark").1.contains("Auto"));
        assert_eq!(dark_tile_state("auto", "light").0, false);
        assert_eq!(dark_tile_state("dark", "dark"), (true, "On".to_string()));
        assert_eq!(dark_tile_state("light", "light"), (false, "Off".to_string()));
        assert_eq!(dark_next_mode("dark"), "light");
        assert_eq!(dark_next_mode("light"), "dark");
    }

    #[test]
    fn wifi_open_and_subtitles() {
        assert!(wifi_is_open("--"));
        assert!(wifi_is_open(""));
        assert!(wifi_is_open("Open"));
        assert!(!wifi_is_open("WPA2"));
        assert!(!wifi_is_open("WPA1 WPA2"));
        assert_eq!(wifi_subtitle(true, "WPA2", 78), "Connected \u{b7} WPA2 \u{b7} 78% \u{b7} Good");
        assert_eq!(wifi_subtitle(false, "--", 55), "55% \u{b7} Fair");
        assert_eq!(wifi_subtitle(false, "", 0), "Open network");
        assert_eq!(bt_subtitle(true, true, "AirPods", "AA:BB"), "Connected \u{b7} AA:BB");
        assert_eq!(bt_subtitle(false, false, "AA:BB", "AA:BB"), "Not paired");
    }

    #[test]
    fn night_mode_control_wins_over_theme() {
        // control.toml is authoritative; theme.toml is the
        // migration fallback; neither means off.
        assert!(night_mode_from(Some(true), Some(false)));
        assert!(!night_mode_from(Some(false), Some(true)));
        assert!(night_mode_from(None, Some(true)));
        assert!(!night_mode_from(None, None));
    }

    #[test]
    fn list_layout_balanced_padding() {
        let m = markhor_theme::Metrics::default();
        let l = list_layout(&m, 384, 3, false, false);
        // Header/rows start at the pad; the card ends one
        // pad below the last row; toggle ends at the pad.
        assert_eq!(l.back.0, m.card_padding);
        assert_eq!(l.toggle.0 + l.toggle.2, 384 - m.card_padding);
        assert_eq!(l.panel_h - (l.rows_y + 3 * l.row_h), m.card_padding);
        // Rows cap at 8 visible; password + status grow the
        // card and keep the bottom pad.
        let big = list_layout(&m, 384, 20, true, true);
        assert_eq!(big.visible, 8);
        assert!(big.panel_h > l.panel_h);
        assert_eq!(big.panel_h - (big.status_y.unwrap() + m.menu_item_height), m.card_padding);
        assert_eq!(big.pw_connect.0 + big.pw_connect.2, 384 - m.card_padding);
    }

    #[test]
    fn list_scrollbar_geometry() {
        // 20 rows, 8 visible: thumb in right gutter,
        // travel ends at track bottom.
        let m = markhor_theme::Metrics::default();
        let l = list_layout(&m, 384, 20, false, false);
        let (tx, ty, th, thumb_y, thumb_h, max_off, page) =
            list_scrollbar(&m, 384, &l, 20, 0).unwrap();
        assert_eq!((tx, ty, max_off, page), (374, l.rows_y, 12, 8));
        assert_eq!(th, 8 * l.row_h);
        assert_eq!(thumb_y, ty);
        let end = list_scrollbar(&m, 384, &l, 20, 12).unwrap();
        assert_eq!(end.3 + end.4, ty + th);
        assert_eq!(thumb_h, end.4);
        // Fits: no thumb.
        assert!(list_scrollbar(&m, 384, &l, 8, 0).is_none());
    }

    #[test]
    fn keysym_printable_only() {
        assert_eq!(keysym_to_char(0x61), Some('a'));
        assert_eq!(keysym_to_char(0x21), Some('!'));
        assert_eq!(keysym_to_char(0x20), Some(' '));
        assert_eq!(keysym_to_char(0xff0d), None); // Return
        assert_eq!(keysym_to_char(0xffe1), None); // Shift
    }

    #[test]
    fn pending_timeouts_and_readback_verdicts() {
        assert_eq!(pending_timeout_ms("wifi-connect"), 10_000);
        assert_eq!(pending_timeout_ms("bt-pair"), 10_000);
        assert_eq!(pending_timeout_ms("wifi-toggle"), 5_000);
        assert!(!pending_expired("wifi-toggle", 4_999));
        assert!(pending_expired("wifi-toggle", 5_000));
        assert!(verify_readback("Wi-Fi", true, Some(true)).is_ok());
        assert!(verify_readback("Wi-Fi", true, Some(false)).is_err());
        assert!(verify_readback("Wi-Fi", false, None).unwrap().contains("could not be verified"));
        // Settle polls until proof, bounded.
        let calls = std::cell::Cell::new(0);
        let got = readback_settle(true, || {
            calls.set(calls.get() + 1);
            if calls.get() >= 2 { Some(true) } else { Some(false) }
        });
        assert_eq!(got, Some(true));
    }
}
