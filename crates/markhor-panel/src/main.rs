// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-panel — the menu bar. A translucent ARGB bar pinned to the top of
//! the screen (height from the panel_height token) with: an Markhor menu,
//! the active application's name + menu, a Window menu wired to markhor-wm over
//! IPC, honest probe-based status items (shown only when the hardware
//! exists), Control Hub / Moonlight buttons, and a weekday/date clock.
//! Menus are real dropdown windows with hover tracking and keyboard
//! navigation. v0.0.213: left-clicking the Wi-Fi / Bluetooth / Sound /
//! Battery status items opens a working dropdown (radio/power toggles,
//! network and device lists, a draggable volume slider with mute and
//! output-device selection, battery state) wired to the markhor-core
//! backends; every action logs a PANEL_ACTION line. All sizes/colours
//! come from markhor-theme tokens.

use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;

use markhor_theme::{LiveTheme, Rgba};

mod sni;

type Conn = markhor_x11::Conn;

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

#[derive(Clone)]
struct Item {
    label: String,
    action: String, // "" = separator when label is "-"
    enabled: bool,
}

/// v0.0.213 slider math (pure, unit-tested; same contract
/// as markhor-control): pointer x on a track -> 0..=100, and
/// the inverse for the knob centre.
fn slider_pct_at(x: i32, track_x: i32, track_w: i32) -> i32 {
    if track_w <= 0 {
        return 0;
    }
    (((x - track_x) as f64 / track_w as f64) * 100.0).round().clamp(0.0, 100.0) as i32
}

fn slider_knob_x(pct: i32, track_x: i32, track_w: i32) -> i32 {
    track_x + (pct.clamp(0, 100) as f64 / 100.0 * track_w.max(0) as f64).round() as i32
}

/// Slider row track inside a dropdown card: the menu
/// text inset (menu_padding_x token, v0.0.227; was
/// literal 14) at both ends, label above the track.
fn slider_track(menu_w: i32, m: &markhor_theme::Metrics) -> (i32, i32) {
    let inset = m.menu_padding_x.max(0);
    (inset, (menu_w - 2 * inset).max(1))
}

/// A slider row encodes its position in its action
/// ("slider:sound:42"), the same encoding style as the
/// pub:/win-move-space: actions.
fn parse_slider_pct(action: &str) -> Option<i32> {
    action.strip_prefix("slider:sound:")?.parse().ok()
}

/// Row height: separators are thin, the slider row is a
/// label plus a track, everything else is one menu row.
fn item_h(item: &Item, m: &markhor_theme::Metrics) -> i32 {
    if item.label == "-" {
        m.menu_separator_height.max(1)
    } else if parse_slider_pct(&item.action).is_some() {
        // r100fix1 spacing: label row + spacing_sm gap +
        // 6px track + spacing_sm bottom pad (was label +
        // spacing_md total, track attached to the label).
        m.menu_item_height + 2 * m.spacing_sm + 6
    } else {
        m.menu_item_height
    }
}

/// An open network needs no password (nmcli: "--").
fn wifi_is_open(security: &str) -> bool {
    let sec = security.trim();
    sec.is_empty() || sec == "--" || sec.eq_ignore_ascii_case("open") || sec.eq_ignore_ascii_case("none")
}

/// Actions that keep the dropdown open and refresh it in
/// place (toggles, connect/disconnect, mute, output
/// selection) instead of dismissing like a normal menu.
fn stay_open_action(action: &str) -> bool {
    matches!(action, "wifi-toggle" | "bt-toggle" | "sound-mute" | "mic-mute")
        || action.starts_with("wifi-net:")
        || action.starts_with("bt-dev:")
        || action.starts_with("sink:")
}

/// One diagnosable line per user action (v0.0.213).
fn panel_log(action: &str, detail: &str) {
    println!("PANEL_ACTION {} {}", action, detail);
    markhor_core::log("markhor-panel", &format!("PANEL_ACTION {} {}", action, detail));
}

/// 2026-12-20 audit S5-029: menu-bar colour. Comp-on the
/// slider is true alpha; comp-off/RDP (the primary mode) X11
/// has no alpha, so blend the surface toward the wallpaper's
/// average colour like the Dock does, clamped to >= 0.55 so
/// bar text stays readable over any wallpaper. The old code
/// forced alpha 1.0 comp-off — a dead Settings stepper
/// (0.3 vs 1.0 pixel diff 0.0). `alpha` is the EFFECTIVE
/// alpha (Metrics::effective_panel_alpha): S14-024, when
/// Menu bar opacity is Theme the theme's surface_alpha
/// reaches here too, so the Theme Editor's Surface opacity
/// moves the bar comp-off instead of painting it opaque.
fn bar_colour(surface: Rgba, alpha: f64, comp_off: bool, wallpaper_avg: Option<(f64, f64, f64)>) -> Rgba {
    if !comp_off {
        return surface.with_alpha(alpha.clamp(0.0, 1.0));
    }
    let a = alpha.clamp(0.55, 1.0);
    match wallpaper_avg {
        Some((r, g, b)) => Rgba(
            surface.0 * a + r * (1.0 - a),
            surface.1 * a + g * (1.0 - a),
            surface.2 * a + b * (1.0 - a),
            1.0,
        ),
        None => surface.with_alpha(1.0),
    }
}

/// S5-017 type-ahead: first enabled item whose label starts
/// with `buf` (case-insensitive), searching from `from`
/// and wrapping. -1 = none.
fn type_ahead(items: &[Item], buf: &str, from: i32) -> i32 {
    if items.is_empty() || buf.is_empty() {
        return -1;
    }
    let b = buf.to_lowercase();
    for k in 0..items.len() {
        let i = ((from.max(0) as usize) + k) % items.len();
        let it = &items[i];
        if it.enabled && it.label != "-" && it.label.to_lowercase().starts_with(&b) {
            return i as i32;
        }
    }
    -1
}

/// S5-017: neighbouring menu index, wrapping both ends.
/// R104: only these kinds own a status dropdown. SNI
/// indicator items (sni:<svc>) activate their owner app;
/// hover/keyboard menu-walk used to pass them to
/// open_status_menu, whose default arm built the BATTERY
/// menu under an indicator icon.
/// R154: fingerprint of published app menus for the
/// build cache key. Title+item-count alone meant an app
/// republishing the same menus with a changed label or
/// enabled state (Undo greying, a new recent file) kept
/// serving the stale menu until focus changed.
fn published_menus_fingerprint(menus: &[PubMenu]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |bytes: &[u8]| {
        for &b in bytes {
            h ^= b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h ^= 0xff;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    for m in menus {
        mix(m.title.as_bytes());
        for it in &m.items {
            mix(it.label.as_bytes());
            mix(&[it.enabled as u8]);
        }
    }
    h
}

/// R180: only the primary button activates panel items.
/// The click branch previously caught every remaining
/// button, so middle-click, side buttons and horizontal
/// wheel (6/7) over Sound/CC/clock opened targets exactly
/// like a left click. Pure.
fn panel_primary_click(detail: u8) -> bool {
    detail == 1
}

/// R185: SNI status kind carries service AND object
/// path. Service alone collided when one app registers
/// two indicators (different paths): both tiles shared
/// a kind and every click activated the first item.
/// Bus names contain no '|', paths start with '/'. Pure.
fn sni_kind(service: &str, path: &str) -> String {
    format!("sni:{}|{}", service, path)
}
fn parse_sni_kind(kind: &str) -> Option<(&str, &str)> {
    kind.strip_prefix("sni:")?.split_once('|')
}

/// R187: off/muted status glyphs get a diagonal slash,
/// not only dimming — owner verdict: enabled and
/// disabled panel icons looked identical (only the
/// vendored on-glyphs exist; no wifi-off/volume-x).
/// Pure predicate + one draw helper, both orientations.
fn status_off_slash(kind: &str, off: bool) -> bool {
    off && matches!(kind, "wifi" | "bluetooth" | "sound")
}

/// r300fix (dim, off): connected = bright; radio on but
/// not connected = dim, NO slash (slash means off);
/// radio off = dim + slash. Pure.
fn wifi_icon_state(connected: bool, radio_on: bool) -> (bool, bool) {
    if connected { (false, false) }
    else if radio_on { (true, false) }
    else { (true, true) }
}
fn bt_icon_state(powered: Option<bool>, connected: bool) -> (bool, bool) {
    if connected || powered == Some(true) { (false, false) }
    else if powered == Some(false) { (true, true) }
    else { (true, false) }
}
/// r300fix2 batch B: speaker glyph for the bar (one
/// mapping, unit-tested here): muted/0 = mute cross,
/// ~20% one wave, ~50% two, ~100% three. Delegates to
/// the shared core mapping so panel/Settings/Hub/OSD
/// never disagree.
fn sound_glyph(volume: Option<i32>, muted: bool) -> &'static str {
    markhor_core::volume_glyph(volume, muted)
}

/// r300fix2 batch B: Wi-Fi arcs lit by signal (macOS
/// menu-bar shape: dot + three arcs, weak signal lights
/// only the inner arcs). Connected with unknown signal
/// lights all three; disconnected/off lights none (the
/// caller dims, and slashes when the radio is off).
/// Pure.
fn wifi_arcs(signal: Option<i32>, connected: bool) -> u8 {
    if !connected {
        return 0;
    }
    match signal {
        None => 3,
        Some(v) if v >= 67 => 3,
        Some(v) if v >= 34 => 2,
        Some(v) if v > 0 => 1,
        Some(_) => 1,
    }
}

/// Draw the Wi-Fi fan vectorially (no vendored
/// signal-variant glyphs exist; the single lucide:wifi
/// always showed full arcs whatever the signal — owner
/// item 5). `lit` arcs at full ink, the rest faint so
/// the state reads at 16 px. Box is (x, y, 16, 16).
fn draw_wifi_icon(ctx: &cairo::Context, x: f64, y: f64, lit: u8, col: Rgba) {
    ctx.save().unwrap();
    ctx.set_line_width(1.9);
    ctx.set_line_cap(cairo::LineCap::Round);
    let (cx, cy) = (x + 8.0, y + 13.2);
    for (i, r) in [3.6, 6.4, 9.2].iter().enumerate() {
        let a = if (i as u8) < lit { col.3 } else { (col.3 * 0.22).max(0.18) };
        markhor_render::set(ctx, col.with_alpha(a));
        ctx.arc(cx, cy, *r, -2.35, -0.79);
        let _ = ctx.stroke();
    }
    markhor_render::set(ctx, col.with_alpha(if lit > 0 { col.3 } else { (col.3 * 0.22).max(0.18) }));
    ctx.arc(cx, cy, 1.15, 0.0, std::f64::consts::TAU);
    let _ = ctx.fill();
    ctx.restore().unwrap();
}

/// Spotlight magnifier geometry (pure): lens centre +
/// radius and the handle endpoints, for a slot centred
/// at (cx, cy). Panel only (owner r300fix3 item 5: the
/// previous mark still read as an immature generic
/// search/Q — measured ink 14x13 in the 25 px bar, a
/// big empty lens (outer Ø12.8, 2.0 stroke) with a thin
/// 4.6 px tail, next to the 14x15 Control Hub mark).
/// The mature macOS proportions at bar size: a smaller
/// lens with a BOLD ring (centreline r 5.0, 2.4 stroke
/// => outer Ø12.4, clear inner Ø7.6) and a SHORT THICK
/// handle (2.8 wide, ~5.2 px of visible length past the
/// ring) leaving the lens at exactly 45 degrees from
/// the ring's centreline, so ring and handle merge with
/// no notch or gap. Ink bbox 14.3x14.3 — the same ink
/// weight/extent as the neighbouring panel glyphs
/// (Wi-Fi 1.9 stroke, Control Hub pills, 16 px lucide
/// status glyphs) — optically centred on the slot: the
/// lens sits up-left by half the bbox asymmetry.
const SPOT_RING_W: f64 = 2.4;
const SPOT_HANDLE_W: f64 = 2.8;
fn spotlight_geom(cx: f64, cy: f64) -> (f64, f64, f64, f64, f64, f64, f64) {
    let r = 5.0;
    // Handle tip centre 10.0 from the lens centre along
    // the 45-degree diagonal; its round cap reaches
    // 10.0 + SPOT_HANDLE_W/2. Bbox half-extents from the
    // lens centre: left/top r + ring/2 = 6.2, right/
    // bottom (10.0 + handle/2 * cos45) projected = 8.06.
    // Shift the lens up-left by (8.06 - 6.2) / 2 = 0.93
    // so the ink bbox centres exactly on (cx, cy).
    let (lx, ly) = (cx - 0.93, cy - 0.93);
    let d = std::f64::consts::FRAC_1_SQRT_2;
    // Start ON the ring centreline (hidden inside the
    // bold ring), end at the tip centre.
    let (hx1, hy1) = (lx + r * d, ly + r * d);
    let (hx2, hy2) = (lx + 10.0 * d, ly + 10.0 * d);
    (lx, ly, r, hx1, hy1, hx2, hy2)
}

fn draw_spotlight_icon(ctx: &cairo::Context, cx: f64, cy: f64, col: Rgba) {
    let (lx, ly, r, hx1, hy1, hx2, hy2) = spotlight_geom(cx, cy);
    ctx.save().unwrap();
    markhor_render::set(ctx, col);
    ctx.set_line_cap(cairo::LineCap::Round);
    // Handle first, ring over its root: one merged mark,
    // no seam where the handle meets the lens.
    ctx.set_line_width(SPOT_HANDLE_W);
    ctx.move_to(hx1, hy1);
    ctx.line_to(hx2, hy2);
    let _ = ctx.stroke();
    ctx.set_line_width(SPOT_RING_W);
    ctx.arc(lx, ly, r, 0.0, std::f64::consts::TAU);
    let _ = ctx.stroke();
    ctx.restore().unwrap();
}

/// Control Hub mark: the macOS two-toggle-pills icon,
/// drawn vectorially. The hand-drawn pills before read
/// as an odd half-moon and the lucide sliders glyph
/// read as a settings list (owner top-icons item);
/// proper pill outlines with opposite knobs read as
/// Control Center at 16 px. Centred on (cx, cy).
fn draw_control_icon(ctx: &cairo::Context, cx: f64, cy: f64, col: Rgba) {
    ctx.save().unwrap();
    markhor_render::set(ctx, col);
    ctx.set_line_width(1.55);
    for (dy, knob_dx) in [(-4.2, 3.2), (4.2, -3.2)] {
        let (px, py, pw, ph) = (cx - 7.5, cy + dy - 3.0, 15.0, 6.0);
        markhor_render::rounded_rect(ctx, px, py, pw, ph, ph / 2.0);
        let _ = ctx.stroke();
        ctx.arc(cx + knob_dx, cy + dy, 1.7, 0.0, std::f64::consts::TAU);
        let _ = ctx.fill();
    }
    ctx.restore().unwrap();
}

/// r300fix2 batch B optimistic mirror (pure): a volume
/// drag / mute tap updates the BAR's sound item at
/// once. Root cause of "icon doesn't change": apply_
/// volume and sound-mute updated only sound_cache +
/// the dropdown label, never status_items — draw_bar
/// repainted the stale glyph until the minute tick.
fn mirror_sound_status(items: &mut [StatusItem], volume: Option<i32>, muted: bool) {
    for item in items.iter_mut().filter(|i| i.kind == "sound") {
        item.vol = volume;
        item.muted = muted;
        // Mute/zero glyph stays full-strength (macOS);
        // dimming it read as "disabled", hiding the x.
        item.dim = false;
        item.off = false;
    }
}

/// Optimistic Wi-Fi mirror for the radio toggle (same
/// stale-bar root cause as sound). Pure.
fn mirror_wifi_status(items: &mut [StatusItem], radio_on: bool) {
    for item in items.iter_mut().filter(|i| i.kind == "wifi") {
        let (dim, off) = wifi_icon_state(false, radio_on);
        item.dim = dim;
        item.off = off;
        if !radio_on {
            item.signal = None;
        }
    }
}

fn draw_off_slash(ctx: &cairo::Context, x: f64, y: f64, col: Rgba) {
    ctx.save().unwrap();
    markhor_render::set(ctx, col);
    ctx.set_line_width(1.8);
    ctx.set_line_cap(cairo::LineCap::Round);
    ctx.move_to(x + 2.0, y + 14.0);
    ctx.line_to(x + 14.0, y + 2.0);
    let _ = ctx.stroke();
    ctx.restore().unwrap();
}

fn is_status_menu_kind(kind: &str) -> bool {
    matches!(kind, "wifi" | "bluetooth" | "sound" | "battery")
}

fn neighbour_menu(cur: usize, n: usize, delta: i32) -> usize {
    if n == 0 { return 0; }
    (cur as i32 + delta).rem_euclid(n as i32) as usize
}

fn sep() -> Item {
    Item { label: "-".into(), action: "".into(), enabled: false }
}

/// Wi-Fi dropdown items (pure): radio toggle, the network
/// list (check = connected, click toggles connect/
/// disconnect), Settings. An empty scan is an honest
/// disabled row, never a fake network.
/// Batch B: dropdown shown instantly from cache; while the
/// first scan is in flight (or after it timed out) the list
/// area says so honestly instead of the menu freezing on
/// nmcli/bluetoothctl/pactl.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum MenuData {
    Ready,
    Loading,
    TimedOut,
}

fn loading_row(kind: &str, data: MenuData) -> Item {
    let label = match (kind, data) {
        ("wifi", MenuData::TimedOut) => "Wi-Fi scan timed out — NetworkManager not responding",
        ("bluetooth", MenuData::TimedOut) => "Bluetooth scan timed out — BlueZ not responding",
        ("sound", MenuData::TimedOut) => "Sound query timed out — audio server not responding",
        ("wifi", _) => "Scanning for networks\u{2026}",
        ("bluetooth", _) => "Scanning for devices\u{2026}",
        _ => "Loading\u{2026}",
    };
    Item { label: label.into(), action: "".into(), enabled: false }
}

#[cfg_attr(not(test), allow(dead_code))] // exercised by unit tests
fn wifi_menu_items(on: bool, nets: &[markhor_core::WifiNetwork]) -> Vec<Item> {
    wifi_menu_items_state(on, nets, MenuData::Ready)
}

fn wifi_menu_items_state(on: bool, nets: &[markhor_core::WifiNetwork], data: MenuData) -> Vec<Item> {
    let mut items = vec![Item {
        label: if on { "Turn Wi-Fi Off".into() } else { "Turn Wi-Fi On".into() },
        action: "wifi-toggle".into(),
        enabled: true,
    }];
    items.push(sep());
    if data != MenuData::Ready && nets.is_empty() {
        items.push(loading_row("wifi", data));
    } else if nets.is_empty() {
        items.push(Item {
            label: if on { "No networks found".into() } else { "Wi-Fi is off".into() },
            action: "".into(),
            enabled: false,
        });
    } else {
        for (i, n) in nets.iter().enumerate() {
            let mut label = format!("{} {}", if n.active { "\u{2713}" } else { " " }, n.ssid);
            if !wifi_is_open(&n.security) {
                label.push_str(&format!(" \u{b7} {}", markhor_core::names::wifi_security_friendly(&n.security)));
            }
            if let Some(l) = markhor_core::names::wifi_signal_label(n.signal) {
                label.push_str(&format!(" \u{b7} {l}")); // R296
            }
            items.push(Item { label, action: format!("wifi-net:{}", i), enabled: true });
        }
    }
    items.push(sep());
    items.push(Item { label: "Wi-Fi Settings\u{2026}".into(), action: "page:wifi".into(), enabled: true });
    items
}

/// Bluetooth dropdown items (pure): power toggle, devices
/// (check = connected; click disconnects / connects /
/// pairs), Settings.
#[cfg_attr(not(test), allow(dead_code))] // exercised by unit tests
fn bt_menu_items(on: bool, devs: &[markhor_core::BtDevice]) -> Vec<Item> {
    bt_menu_items_state(on, devs, MenuData::Ready)
}

fn bt_menu_items_state(on: bool, devs: &[markhor_core::BtDevice], data: MenuData) -> Vec<Item> {
    let mut items = vec![Item {
        label: if on { "Turn Bluetooth Off".into() } else { "Turn Bluetooth On".into() },
        action: "bt-toggle".into(),
        enabled: true,
    }];
    items.push(sep());
    if data != MenuData::Ready && devs.is_empty() {
        items.push(loading_row("bluetooth", data));
    } else if devs.is_empty() {
        items.push(Item {
            label: if on { "No devices found".into() } else { "Bluetooth is off".into() },
            action: "".into(),
            enabled: false,
        });
    } else {
        for (i, d) in devs.iter().enumerate() {
            let state = if d.connected {
                "Connected"
            } else if d.paired {
                "Paired"
            } else {
                "Not paired"
            };
            items.push(Item {
                label: format!("{} {} \u{b7} {}", if d.connected { "\u{2713}" } else { " " }, d.name, state),
                action: format!("bt-dev:{}", i),
                enabled: true,
            });
        }
    }
    items.push(sep());
    items.push(Item { label: "Bluetooth Settings\u{2026}".into(), action: "page:bluetooth".into(), enabled: true });
    items
}

/// Sound dropdown items (pure): volume slider row, mute
/// toggle, output devices (check = default), Settings.
#[cfg_attr(not(test), allow(dead_code))] // exercised by unit tests
fn sound_menu_items(volume: Option<i32>, muted: bool, sinks: &[(String, String, bool)]) -> Vec<Item> {
    sound_menu_items_state(volume, muted, sinks, MenuData::Ready)
}

fn sound_menu_items_state(volume: Option<i32>, muted: bool, sinks: &[(String, String, bool)], data: MenuData) -> Vec<Item> {
    sound_menu_items_mic(volume, muted, sinks, data, None)
}

/// Sound dropdown with the microphone mute control
/// (owner item 12): `mic` is (muted, friendly name)
/// when a real input exists.
fn sound_menu_items_mic(volume: Option<i32>, muted: bool,
                        sinks: &[(String, String, bool)],
                        data: MenuData,
                        mic: Option<(bool, String)>) -> Vec<Item> {
    let mut items = Vec::new();
    if volume.is_none() && data != MenuData::Ready {
        items.push(loading_row("sound", data));
    }
    match volume {
        Some(vol) => {
            let vol = vol.clamp(0, 100);
            items.push(Item {
                label: if muted { format!("Volume {}% \u{b7} Muted", vol) } else { format!("Volume {}%", vol) },
                action: format!("slider:sound:{}", vol),
                enabled: true,
            });
            items.push(Item {
                label: if muted { "Unmute".into() } else { "Mute".into() },
                action: "sound-mute".into(),
                enabled: true,
            });
        }
        None => {
            if data == MenuData::Ready {
                items.push(Item { label: "No output control".into(), action: "".into(), enabled: false });
            }
        }
    }
    if let Some((mic_muted, mic_name)) = mic {
        items.push(Item {
            label: if mic_muted {
                format!("Microphone muted \u{b7} {} \u{b7} tap to unmute", mic_name)
            } else {
                format!("Microphone on \u{b7} {} \u{b7} tap to mute", mic_name)
            },
            action: "mic-mute".into(),
            enabled: true,
        });
    }
    if !sinks.is_empty() {
        items.push(sep());
        for (i, (_name, desc, is_default)) in sinks.iter().enumerate() {
            items.push(Item {
                label: format!("{} {}", if *is_default { "\u{2713}" } else { " " }, desc),
                action: format!("sink:{}", i),
                enabled: true,
            });
        }
    }
    items.push(sep());
    items.push(Item { label: "Sound Settings\u{2026}".into(), action: "page:sound".into(), enabled: true });
    items
}

/// Battery dropdown items (pure): the real charge state,
/// then Settings. The state row is information, disabled
/// so it never reads as a button.
fn battery_menu_items(pct: i64, status: &str) -> Vec<Item> {
    let state = match status {
        "Charging" => "Charging",
        "Full" => "Full \u{b7} Plugged in",
        "Not charging" => "Plugged in",
        "Discharging" => "On battery",
        other if !other.is_empty() => other,
        _ => "Unknown",
    };
    vec![
        // R12: sysfs capacity can read >100 / negative on
        // some hardware; the menu must not print "Battery 101%".
        Item { label: format!("Battery {}% \u{b7} {}", pct.clamp(0, 100), state), action: "".into(), enabled: false },
        sep(),
        Item { label: "Battery Settings\u{2026}".into(), action: "page:battery".into(), enabled: true },
    ]
}

/// One menu-bar status item (v0.0.213): kind drives the
/// glyph and the dropdown, label is the battery percentage
/// (empty for glyph-only items), dim renders the off/
/// muted/not-connected state at reduced alpha.
#[derive(Clone)]
struct StatusItem {
    kind: String,
    label: String,
    dim: bool,
    /// r300fix three-state icons: dim+off = radio off
    /// (slash), dim only = on but not connected,
    /// neither = connected/in use.
    off: bool,
    /// SNI indicator payload (service, path, icon name).
    sni: Option<(String, String, String)>,
    /// Sound item only: real volume + mute, driving
    /// the wave glyph (0/muted, 1, 2, 3 waves).
    vol: Option<i32>,
    muted: bool,
    /// Wi-Fi item only: active-network signal % driving
    /// the lit-arc count (None = unknown/disconnected).
    signal: Option<i32>,
}

/// Item N5: one menu published by the focused app through
/// _MARKHOR_APP_MENU (see markhor_appkit::appmenu). Indices into
/// Panel::published are what _MARKHOR_MENU_ACTION carries back.
#[derive(Clone)]
struct PubItem {
    label: String,
    enabled: bool,
}

#[derive(Clone)]
struct PubMenu {
    title: String,
    items: Vec<PubItem>,
}

#[derive(Clone)]
struct Menu {
    title: String,
    x: i32, // bar coords where the title starts
    w: i32,
    items: Vec<Item>,
}

struct Panel {
    conn: Conn,
    screen: usize,
    root: Window,
    atoms: markhor_x11::Atoms,
    win: Window,
    visual: Visualid,
    colormap: Colormap,
    theme: LiveTheme,
    menus: Vec<Menu>,
    open_menu: Option<usize>,
    menu_win: Option<Window>,
    /// Item P1: the popup margin the open dropdown was created
    /// with (0 under comp-off) — draw + hit-testing must agree
    /// with the window's actual geometry.
    menu_mg: i32,
    /// Item P8: the popup epoch this panel last set/read — when
    /// another shell popup bumps it, our dropdown closes.
    popup_epoch: u32,
    epoch_atom: Atom,
    /// Item P8: root rect of the open dropdown WINDOW (margin
    /// included) + whether we hold the pointer grab on it — the
    /// grab is what makes an outside click reach us at all.
    menu_rect: (i32, i32, i32, i32),
    grabbed: bool,
    menu_hover: i32,
    /// v0.0.173 bounded dropdown: px scroll offset of the
    /// open menu's item viewport (0 for short menus).
    menu_scroll: i32,
    /// v0.0.224 dropdown scrollbar thumb drag + last
    /// scroll instant (thumb was painted, press
    /// activated/dismissed like a row) + server
    /// keymap snapshot refreshed on open.
    menu_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    menu_last_scroll: std::time::Instant,
    keymap: Option<markhor_appkit::Keymap>,
    /// v0.0.19 dropdown entrance motion (MotionKind::Menu).
    menu_entrance: Option<markhor_appkit::Entrance>,
    active_win: Window,
    active_name: String,
    /// Item N5: the focused app's published menus + its
    /// resolved .desktop id (for the About dialog).
    published: Vec<PubMenu>,
    active_desktop: String,
    clock: String,
    status_items: Vec<StatusItem>,
    /// v0.0.213: the open dropdown's menu snapshot (a left
    /// menu or a status menu) + which status kind it is
    /// (None for left menus). open_menu stays the bar
    /// highlight index for left menus.
    dropdown: Option<Menu>,
    dropdown_kind: Option<String>,
    /// Backend snapshots behind the open status menu;
    /// item actions carry indices into these.
    wifi_nets: Vec<markhor_core::WifiNetwork>,
    bt_devs: Vec<markhor_core::BtDevice>,
    sinks: Vec<(String, String, bool)>,
    /// In-flight async backend action (connect/pair/toggle
    /// run off-thread so the bar never freezes).
    pending: Option<(std::sync::mpsc::Receiver<(String, Result<String, String>)>, std::time::Instant, String)>,
    /// Batch B stale-while-revalidate caches: menu-open and
    /// status refresh read these instantly; workers refresh
    /// nmcli/bluetoothctl/pactl/probe data off-thread with
    /// deadlines. (Was: synchronous wifi_list/bt_devices/
    /// sound_sinks/probes on the click path, no timeout.)
    wifi_cache: markhor_appkit::hw_async::Swr<Vec<markhor_core::WifiNetwork>>,
    bt_cache: markhor_appkit::hw_async::Swr<(Vec<markhor_core::BtDevice>, Option<bool>)>,
    sound_cache: markhor_appkit::hw_async::Swr<(Option<i32>, bool, Vec<(String, String, bool)>, Option<(bool, String)>)>,
    status_cache: markhor_appkit::hw_async::Swr<Vec<StatusItem>>,
    /// .desktop scan cache keyed by apps::scan_stamp,
    /// re-stamped at most every 2 s (was: full scan on every
    /// focus change and every menu open).
    apps_cache: Option<(u64, std::time::Instant, Vec<markhor_core::apps::AppEntry>)>,
    /// Interned once (was: intern_atom round-trip per use).
    app_menu_atom: Atom,
    menu_action_atom: Atom,
    /// Built-menus cache key: rebuild only when the active
    /// app / published menus / theme actually changed, not
    /// on every hover switch along the bar.
    menus_key: String,
    /// Latest-wins volume applier (debounced, off-thread,
    /// timed pactl) — drags no longer fork pactl on the UI
    /// thread per motion tick.
    slider_applier: markhor_appkit::hw_async::LatestWins,
    /// In-progress volume-slider drag (pct, last apply).
    drag_slider: Option<(i32, std::time::Instant)>,
    /// panel.toml mtime last applied (config sync poll).
    panel_mtime: Option<std::time::SystemTime>,
    /// Item P7: per-status-item hit rects (x, w, kind) recorded
    /// by draw_bar, so a right-click knows WHICH item it hit.
    status_rects: Vec<(i32, i32, String)>,
    glyphs: markhor_render::GlyphCache,
    icons: markhor_render::IconCache,
    sni_items: sni::Shared,
    sni_sig: String,
    /// Item P7: menu-bar item visibility/format (panel.toml).
    items_cfg: PanelItems,
    /// Item P7: shared context menu for bar items.
    ctx: markhor_appkit::ContextMenu,
    cc_rect: (i32, i32),
    spot_rect: (i32, i32),
    clock_rect: (i32, i32),
    /// R12: along-axis end of the menus partition (where the
    /// status/clock stack begins), recorded by draw_bar. Menu
    /// titles past it are clipped in paint; their hit rects
    /// must not steal clicks/hover from the status items they
    /// overflow onto (narrow bar / many published app menus).
    /// Keyboard walk still reaches every menu.
    menus_limit: i32,
    /// Retained-mode bar scene (v0.0.36).
    scene: markhor_render::scene::Scene,
    /// v0.0.39: retained dropdown scene (backdrop/shadow +
    /// card + per-item nodes) — settled hover repaints only
    /// the two affected item rows.
    menu_scene: markhor_render::scene::Scene,
    menu_prev_alpha: f64,
    /// S5-005: the Log Out confirmation (window, sheet, size).
    confirm: Option<(Window, markhor_appkit::sheets::AlertSheet, i32, i32)>,
    /// S5-017 type-ahead buffer + last keystroke.
    type_buf: (String, std::time::Instant),
    /// Owner #14: menu-open must be instant from cache.
    /// (n_desktops, current_desktop) cached off the open
    /// path (was: two get_property replies per build/open);
    /// battery snapshot cached likewise (was: sysfs probe
    /// on open); app-menu re-read scheduled AFTER the
    /// dropdown is shown, applied in place if it changed
    /// (was: window_class + apps scan + property fetch
    /// blocking the click); .desktop rescan on a worker
    /// (was: full scan on the UI thread when the stamp
    /// changed).
    desktops_cache: (u32, u32),
    battery_cache: (i64, String),
    menu_refresh_pending: bool,
    apps_rx: Option<std::sync::mpsc::Receiver<(u64, Vec<markhor_core::apps::AppEntry>)>>,
    /// Owner #14: dropdown geometry cache (was: pango
    /// text_size per item on every show/draw/hover hit-test).
    menu_geom_cache: std::cell::RefCell<Option<(u64, (i32, i32, i32, i32, i32))>>,
    /// Autohide state: true = slid off-edge (2px strip).
    hidden: bool,
    /// R5: input focus before a dropdown/confirm stole it;
    /// restored on close (was: focus reverted to root and
    /// the app lost the keyboard until the next click).
    prev_focus: Option<Window>,
}

/// Owner 2026-12-30: panel position (Xfce-grade, mac-like
/// default). Config: `position` in panel.toml
/// (~/.config/markhor/panel.toml), one of
/// "top" | "bottom" | "left" | "right"; missing/invalid =
/// "top". Applied live on config change (mtime poll).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PanelPos {
    Top,
    Bottom,
    Left,
    Right,
}

impl PanelPos {
    fn parse(s: Option<&str>) -> PanelPos {
        match s.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
            Some("bottom") => PanelPos::Bottom,
            Some("left") => PanelPos::Left,
            Some("right") => PanelPos::Right,
            _ => PanelPos::Top,
        }
    }
    fn name(self) -> &'static str {
        match self {
            PanelPos::Top => "top",
            PanelPos::Bottom => "bottom",
            PanelPos::Left => "left",
            PanelPos::Right => "right",
        }
    }
    fn vertical(self) -> bool {
        matches!(self, PanelPos::Left | PanelPos::Right)
    }
}

/// Bar thickness: panel_height token horizontally; vertical
/// bars need room for stacked glyphs/clock, so at least 44.
fn panel_thickness(m: &markhor_theme::Metrics, pos: PanelPos) -> i32 {
    if pos.vertical() {
        m.panel_height.max(44)
    } else {
        m.panel_height
    }
}

/// Bar window rect (x, y, w, h) for a position.
/// R28: on the primary monitor, not spanning every
/// monitor in the X screen.
fn panel_rect(pos: PanelPos, mon: markhor_x11::Monitor, thick: i32)
    -> (i32, i32, i32, i32)
{
    match pos {
        PanelPos::Top => (mon.x, mon.y, mon.w, thick),
        PanelPos::Bottom => (mon.x, mon.bottom() - thick, mon.w, thick),
        PanelPos::Left => (mon.x, mon.y, thick, mon.h),
        PanelPos::Right => (mon.right() - thick, mon.y, thick, mon.h),
    }
}

/// _NET_WM_STRUT_PARTIAL (12 cardinals: left, right, top,
/// bottom, left_start_y, left_end_y, right_start_y,
/// right_end_y, top_start_x, top_end_x, bottom_start_x,
/// bottom_end_x) reserving the bar's edge in the work area.
fn panel_strut(pos: PanelPos, mon: markhor_x11::Monitor,
               sw: i32, sh: i32, thick: i32) -> [u32; 12] {
    // R28: inset measured from the screen edge to the
    // bar's inner edge; the partial range spans only the
    // primary monitor.
    let mut s = [0u32; 12];
    match pos {
        PanelPos::Top => {
            s[2] = (mon.y + thick).max(0) as u32;
            s[8] = mon.x.max(0) as u32;
            s[9] = (mon.right() - 1).max(0) as u32;
        }
        PanelPos::Bottom => {
            s[3] = (sh - (mon.bottom() - thick)).max(0) as u32;
            s[10] = mon.x.max(0) as u32;
            s[11] = (mon.right() - 1).max(0) as u32;
        }
        PanelPos::Left => {
            s[0] = (mon.x + thick).max(0) as u32;
            s[4] = mon.y.max(0) as u32;
            s[5] = (mon.bottom() - 1).max(0) as u32;
        }
        PanelPos::Right => {
            s[1] = (sw - (mon.right() - thick)).max(0) as u32;
            s[6] = mon.y.max(0) as u32;
            s[7] = (mon.bottom() - 1).max(0) as u32;
        }
    }
    s
}

/// Dropdown card top-left for a menu anchored at `along`
/// (x for top/bottom, y for left/right): below a top bar,
/// above a bottom bar, right of a left bar, left of a
/// right bar, clamped on-screen.
fn dropdown_card_pos(
    pos: PanelPos,
    along: i32,
    card_w: i32,
    card_h: i32,
    mon: markhor_x11::Monitor,
    thick: i32,
) -> (i32, i32) {
    // R166: `along` is bar-local; the card lands in root
    // coords on the primary monitor (which may not start
    // at 0,0 and is not the whole screen).
    match pos {
        PanelPos::Top => (
            mon.x + (along + 2).clamp(2, (mon.w - card_w - 6).max(2)),
            mon.y + thick + 4),
        PanelPos::Bottom => (
            mon.x + (along + 2).clamp(2, (mon.w - card_w - 6).max(2)),
            (mon.bottom() - thick - 4 - card_h).max(mon.y + 2),
        ),
        PanelPos::Left => (
            mon.x + thick + 4,
            mon.y + along.clamp(2, (mon.h - card_h - 6).max(2))),
        PanelPos::Right => (
            (mon.right() - thick - 4 - card_w).max(mon.x + 2),
            mon.y + along.clamp(2, (mon.h - card_h - 6).max(2)),
        ),
    }
}

/// Item P7 (v0.0.14): which items the menu bar shows, from
/// panel.toml (Settings > Menu Bar). Every flag defaults ON;
/// the clock format options default to the macOS 24-hour look.
#[derive(Clone)]
struct PanelItems {
    battery: bool,
    wifi: bool,
    bluetooth: bool,
    sound: bool,
    spotlight: bool,
    control_center: bool,
    clock_seconds: bool,
    clock_24h: bool,
    position: PanelPos,
    /// panel.toml autohide: bar slides off its edge,
    /// 2px reveal strip remains (owner item 26).
    autohide: bool,
}

fn load_panel_items() -> PanelItems {
    let v = markhor_core::read_toml_json(&markhor_core::config_file("panel.toml"));
    let get = |k: &str, d: bool| v.get(k).and_then(|b| b.as_bool()).unwrap_or(d);
    PanelItems {
        battery: get("show_battery", true),
        wifi: get("show_wifi", true),
        bluetooth: get("show_bluetooth", true),
        sound: get("show_sound", true),
        spotlight: get("show_spotlight", true),
        control_center: get("show_control_center", true),
        clock_seconds: get("clock_seconds", false),
        clock_24h: get("clock_24h", true),
        position: PanelPos::parse(v.get("position").and_then(|p| p.as_str())),
        autohide: get("autohide", false),
    }
}

fn panel_toml_mtime() -> Option<std::time::SystemTime> {
    std::fs::metadata(markhor_core::config_file("panel.toml"))
        .ok()
        .and_then(|m| m.modified().ok())
}

/// "Tue 8 Dec  21:37" -> ("21", "37") for the vertical bar.
fn clock_hh_mm(clock: &str) -> (String, String) {
    if let Some(i) = clock.find(':') {
        let hh: String = clock[..i].chars().rev().take_while(|c| c.is_ascii_digit())
            .collect::<Vec<_>>().into_iter().rev().collect();
        let mm: String = clock[i + 1..].chars().take_while(|c| c.is_ascii_digit()).collect();
        if !hh.is_empty() && !mm.is_empty() {
            return (hh, mm);
        }
    }
    (clock.to_string(), String::new())
}

fn now_clock(items: &PanelItems) -> String {
    // Format like macOS: "Tue 8 Dec  21:37". In-process local
    // time (perf 2026-12-23: this forked `date` on every 30 ms
    // loop pass — 33 subprocesses/s at idle).
    let Some(p) = markhor_core::local_time_parts() else { return String::new() };
    const WD: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    const MO: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun",
                            "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let sec = if items.clock_seconds { format!(":{:02}", p.s) } else { String::new() };
    let time = if items.clock_24h {
        format!("{:02}:{:02}{}", p.h, p.mi, sec)
    } else {
        let h12 = match p.h % 12 { 0 => 12, h => h };
        format!("{:02}:{:02}{} {}", h12, p.mi, sec, if p.h < 12 { "AM" } else { "PM" })
    };
    format!("{} {:2} {}  {}", WD[p.wday], p.d, MO[(p.m - 1) as usize], time)
}

/// Worker-thread fetchers for the SWR caches (Batch B).
/// These are the ONLY panel paths that fork nmcli /
/// bluetoothctl / pactl for reading state, and they never
/// run on the UI thread.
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

fn fetch_sound() -> (Option<i32>, bool, Vec<(String, String, bool)>,
                     Option<(bool, String)>) {
    let sinks = markhor_core::sound_sinks();
    let mic_name = markhor_core::sound_input_name();
    let mic = if mic_name.is_empty() { None } else {
        Some((markhor_core::sound_input_muted(), mic_name))
    };
    (markhor_core::sound_volume(), markhor_core::sound_muted(), sinks, mic)
}

/// /proc/net/wireless link quality (0..70 on most
/// drivers) -> signal %. Pure.
fn parse_wireless_signal(text: &str) -> Option<i32> {
    text.lines().skip(2).filter_map(|line| {
        let (_, rest) = line.split_once(':')?;
        let link: f64 = rest.split_whitespace().nth(1)?
            .trim_end_matches('.').parse().ok()?;
        Some(((link / 70.0) * 100.0).round().clamp(0.0, 100.0) as i32)
    }).max()
}

/// NM device-status Wi-Fi state when the sysfs probe
/// misses the radio: Some((connected, radio_on)).
/// Pure parse of `nmcli -t -f DEVICE,TYPE,STATE`.
fn parse_nmcli_wifi_state(text: &str) -> Option<(bool, bool)> {
    for line in text.lines() {
        let f: Vec<&str> = line.split(':').collect();
        if f.len() >= 3 && f[1] == "wifi" {
            return Some(match f[2] {
                "connected" => (true, true),
                "unavailable" | "unmanaged" => (false, false),
                _ => (false, true),
            });
        }
    }
    None
}

fn cmd_on_path(cmd: &str) -> bool {
    std::env::var_os("PATH").map(|paths| {
        std::env::split_paths(&paths).any(|d| d.join(cmd).is_file())
    }).unwrap_or(false)
}

fn fetch_status_items(cfg: &PanelItems) -> Vec<StatusItem> {
    let mut items = Vec::new();
    if cfg.battery {
        if let markhor_core::probe::Probe::Available(v) = markhor_core::probe::battery() {
            if let Some(p) = v.get("percent").and_then(|p| p.as_i64()) {
                if p >= 0 {
                    items.push(StatusItem { kind: "battery".into(), label: markhor_appkit::fmt_percent(p as i64), dim: false, off: false, sni: None, vol: None, muted: false, signal: None });
                }
            }
        }
    }
    if cfg.wifi {
        // Signal for the lit arcs: /proc/net/wireless link
        // quality first (no fork); the NM active network
        // otherwise. An NM-active network also proves the
        // radio exists when the sysfs probe misses it
        // (icon vanished / read disconnected while joined).
        let proc_signal = std::fs::read_to_string("/proc/net/wireless").ok()
            .and_then(|t| parse_wireless_signal(&t));
        let probe = markhor_core::probe::wifi();
        let need_nm = proc_signal.is_none();
        let nm_active = if need_nm && cmd_on_path("nmcli") {
            markhor_core::wifi_list().into_iter().find(|n| n.active)
        } else { None };
        match probe {
            markhor_core::probe::Probe::Available(v) => {
                let connected = v.get("connected").and_then(|c| c.as_bool()).unwrap_or(false)
                    || nm_active.is_some();
                let radio_on = v.get("radio_on").and_then(|c| c.as_bool()).unwrap_or(true);
                let (dim, off) = wifi_icon_state(connected, radio_on);
                let signal = if connected {
                    proc_signal.or_else(|| nm_active.as_ref().map(|n| n.signal))
                } else { None };
                items.push(StatusItem { kind: "wifi".into(), label: String::new(), dim, off, sni: None, vol: None, muted: false, signal });
            }
            markhor_core::probe::Probe::Unavailable(_) => {
                if let Some(net) = nm_active {
                    items.push(StatusItem { kind: "wifi".into(), label: String::new(), dim: false, off: false, sni: None, vol: None, muted: false, signal: Some(net.signal) });
                } else if cmd_on_path("nmcli") {
                    // Radio off/disconnected must still show
                    // (dim/slash), not vanish, when NM knows
                    // the device but sysfs probing missed it.
                    let out = std::process::Command::new("nmcli")
                        .args(["-t", "-f", "DEVICE,TYPE,STATE", "device", "status"])
                        .output().ok()
                        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
                        .unwrap_or_default();
                    if let Some((connected, radio_on)) = parse_nmcli_wifi_state(&out) {
                        let (dim, off) = wifi_icon_state(connected, radio_on);
                        items.push(StatusItem { kind: "wifi".into(), label: String::new(), dim, off, sni: None, vol: None, muted: false, signal: None });
                    }
                }
            }
        }
    }
    if cfg.bluetooth {
        if let markhor_core::probe::Probe::Available(v) = markhor_core::probe::bluetooth() {
            let powered = v.get("powered").and_then(|p| p.as_bool());
            let connected = v.get("connected").and_then(|c| c.as_bool()).unwrap_or(false);
            let (dim, off) = bt_icon_state(powered, connected);
            items.push(StatusItem { kind: "bluetooth".into(), label: String::new(), dim, off, sni: None, vol: None, muted: false, signal: None });
        }
    }
    if cfg.sound {
        let volume = markhor_core::sound_volume();
        if volume.is_some() || markhor_core::probe::sound().available() {
            let muted = markhor_core::sound_muted();
            // Full-strength even muted/zero: the mute
            // cross must read (dimming hid it).
            let dim = false;
            items.push(StatusItem { kind: "sound".into(), label: String::new(), dim, off: false, sni: None, vol: volume, muted, signal: None });
        }
    }
    items
}

impl Panel {
    fn bar_h(&self) -> i32 {
        self.theme.metrics.panel_height
    }

    fn pos(&self) -> PanelPos {
        self.items_cfg.position
    }

    fn thickness(&self) -> i32 {
        panel_thickness(&self.theme.metrics, self.pos())
    }

    /// Pointer root coords -> along-bar coordinate
    /// (x horizontal, y vertical). Menu/status rects are
    /// stored along-axis, so hit tests share one code path.
    fn along(&self, root_x: i32, root_y: i32) -> i32 {
        // R166: rects are bar-local; root coords convert
        // through the primary monitor origin.
        let mon = markhor_x11::primary_monitor(&self.conn, self.screen);
        if self.pos().vertical() { root_y - mon.y } else { root_x - mon.x }
    }

    fn in_bar(&self, root_x: i32, root_y: i32) -> bool {
        let mon = markhor_x11::primary_monitor(&self.conn, self.screen);
        let (x, y, w, h) = panel_rect(self.pos(), mon, self.thickness());
        root_x >= x && root_x < x + w && root_y >= y && root_y < y + h
    }

    /// Apply position/thickness/screen-size: move+resize the
    /// bar window, rewrite struts (work area), close any
    /// dropdown, repaint. Live on panel.toml change.
    fn apply_position(&mut self) {
        self.apply_position_inner(true);
    }

    /// As apply_position, but optionally keep an open
    /// dropdown (round-1 refinement): autohide show/hide,
    /// a theme change and a panel.toml edit that did not
    /// move the bar all used to close the user's open
    /// menu as a side effect.
    fn apply_position_inner(&mut self, close_menu: bool) {
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let (sw, sh) = (sw as i32, sh as i32);
        let thick = self.thickness();
        let mon = markhor_x11::primary_monitor(&self.conn, self.screen);
        let (mut x, mut y, w, h) = panel_rect(self.pos(), mon, thick);
        if self.items_cfg.autohide && self.hidden {
            // Slide off-edge leaving a 2px reveal strip.
            match self.pos() {
                PanelPos::Top => y = mon.y - (thick - 2),
                PanelPos::Bottom => y = mon.bottom() - 2,
                PanelPos::Left => x = mon.x - (thick - 2),
                PanelPos::Right => x = mon.right() - 2,
            }
        }
        if close_menu && self.menu_win.is_some() {
            self.close_dropdown();
        }
        let _ = self.conn.configure_window(
            self.win,
            &ConfigureWindowAux::new()
                .x(x).y(y)
                .width(w.max(1) as u32)
                .height(h.max(1) as u32),
        );
        // Autohide reserves no work area (overlay bar).
        let strut = if self.items_cfg.autohide {
            [0u32; 12]
        } else {
            panel_strut(self.pos(), mon, sw, sh, thick)
        };
        let _ = self.conn.change_property32(
            PropMode::REPLACE, self.win, self.atoms.net_wm_strut_partial,
            AtomEnum::CARDINAL, &strut,
        );
        self.scene.invalidate_all();
        self.menu_geom_cache.borrow_mut().take();
        self.build_menus_cached();
        self.draw_bar();
        let _ = self.conn.flush();
        println!("PANEL_POSITION pos={} rect={},{},{}x{} strut={:?}",
            self.pos().name(), x, y, w, h, &strut[0..4]);
        markhor_core::log("markhor-panel",
            &format!("PANEL_POSITION pos={}", self.pos().name()));
    }

    /// Item N5: re-read the focused app's published menu tree
    /// (_MARKHOR_APP_MENU) and resolve its .desktop id for About.
    fn refresh_app_menus(&mut self) {
        self.published.clear();
        self.active_desktop.clear();
        if self.active_win == 0 {
            return;
        }
        let (instance, class) = markhor_x11::window_class(&self.conn, self.active_win);
        let apps = self.apps_cached();
        for a in &apps {
            let exec0 = a.exec.first().map(|s| s.rsplit('/').next().unwrap_or(s.as_str())).unwrap_or("");
            if a.id.eq_ignore_ascii_case(&class)
                || a.id.eq_ignore_ascii_case(&instance)
                || exec0.eq_ignore_ascii_case(&class)
                || exec0.eq_ignore_ascii_case(&instance)
            {
                self.active_desktop = a.id.clone();
                break;
            }
        }
        if self.app_menu_atom == 0 {
            self.app_menu_atom = self.conn
                .intern_atom(false, b"_MARKHOR_APP_MENU")
                .ok().and_then(|c| c.reply().ok())
                .map(|r| r.atom).unwrap_or(0);
        }
        let atom = self.app_menu_atom;
        if atom == 0 {
            return;
        }
        let Ok(cookie) = self.conn.get_property(false, self.active_win, atom, AtomEnum::ANY, 0, 16384) else {
            return;
        };
        let Ok(rep) = cookie.reply() else { return };
        let Ok(text) = String::from_utf8(rep.value) else { return };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { return };
        if let Some(menus) = v.get("menus").and_then(|m| m.as_array()) {
            for m in menus {
                let title = m.get("title").and_then(|t| t.as_str()).unwrap_or("").to_string();
                let mut items = Vec::new();
                if let Some(arr) = m.get("items").and_then(|i| i.as_array()) {
                    for it in arr {
                        items.push(PubItem {
                            label: it.get("label").and_then(|l| l.as_str()).unwrap_or("").to_string(),
                            enabled: it.get("enabled").and_then(|e| e.as_bool()).unwrap_or(true),
                        });
                    }
                }
                if !title.is_empty() {
                    self.published.push(PubMenu { title, items });
                }
            }
        }
        if !self.published.is_empty() {
            println!("PANEL_APP_MENUS app={} menus={}", self.active_name, self.published.len());
        }
    }

    /// Cached .desktop scan. Owner #14: after the first
    /// (startup) scan this NEVER scans on the UI thread —
    /// a stale cache is returned instantly and a worker
    /// re-stamps + rescans; poll_apps swaps the result in.
    /// (Was: scan_stamp stat-ing every .desktop, plus a
    /// full parse of all of them when it changed, on the
    /// focus-change / menu-open path.)
    fn apps_cached(&mut self) -> Vec<markhor_core::apps::AppEntry> {
        let fresh = self.apps_cache.as_ref()
            .map(|(_, at, _)| at.elapsed() < std::time::Duration::from_secs(30))
            .unwrap_or(false);
        if !fresh && self.apps_rx.is_none() {
            if self.apps_cache.is_none() {
                // First ever: startup, before first paint.
                let stamp = markhor_core::apps::scan_stamp();
                self.apps_cache = Some((stamp, std::time::Instant::now(),
                    markhor_core::apps::scan()));
            } else {
                let (tx, rx) = std::sync::mpsc::channel();
                self.apps_rx = Some(rx);
                std::thread::spawn(move || {
                    let stamp = markhor_core::apps::scan_stamp();
                    let apps = markhor_core::apps::scan();
                    let _ = tx.send((stamp, apps));
                });
            }
        }
        self.apps_cache.as_ref().map(|(_, _, a)| a.clone()).unwrap_or_default()
    }

    fn poll_apps(&mut self) {
        if let Some(rx) = &self.apps_rx {
            if let Ok((stamp, apps)) = rx.try_recv() {
                self.apps_cache = Some((stamp, std::time::Instant::now(), apps));
                self.apps_rx = None;
                println!("PANEL_APPS_RESCANNED");
            }
        }
    }

    /// Owner #14: refresh the off-open-path caches
    /// (desktops, battery) and pre-warm the status-menu
    /// SWR caches so the FIRST Wi-Fi/Bluetooth/Sound open
    /// already has data instead of a "Scanning…" row while
    /// nmcli/bluetoothctl/pactl run. Called at startup and
    /// on the minute tick — never on menu open.
    fn prewarm_caches(&mut self) {
        let n = markhor_x11::get_cardinals(&self.conn, self.root,
            self.atoms.net_number_of_desktops).first().copied().unwrap_or(1);
        let cur = markhor_x11::get_cardinals(&self.conn, self.root,
            self.atoms.net_current_desktop).first().copied().unwrap_or(0);
        self.desktops_cache = (n, cur);
        self.battery_cache = match markhor_core::probe::battery() {
            markhor_core::probe::Probe::Available(v) => (
                v.get("percent").and_then(|p| p.as_i64()).unwrap_or(-1),
                v.get("status").and_then(|s| s.as_str()).unwrap_or("").to_string(),
            ),
            markhor_core::probe::Probe::Unavailable(_) => (-1, String::new()),
        };
        self.wifi_cache.refresh_if_stale(fetch_wifi_nets);
        self.bt_cache.refresh_if_stale(fetch_bt_devs);
        self.sound_cache.refresh_if_stale(fetch_sound);
    }

    fn active_app_name(&mut self) {
        let wins = markhor_x11::get_cardinals(&self.conn, self.root, self.atoms.net_active_window);
        let w = wins.first().copied().unwrap_or(0);
        self.active_win = w;
        if w == 0 {
            self.active_name = "Minder".into(); // desktop focus: markhor-files is our Minder
            self.published.clear();
            self.active_desktop.clear();
            return;
        }
        let (instance, class) = markhor_x11::window_class(&self.conn, w);
        let title = markhor_x11::window_title(&self.conn, w, &self.atoms);
        // v0.0.7: show the app's real display name, not the raw
        // WM_CLASS ("Xfce4-terminal"). Fallback chain: the .desktop
        // entry's Name= (matched by id / Exec basename) -> a title
        // that looks like a bare app name -> the prettified class.
        let apps = self.apps_cached();
        self.active_name =
            match markhor_core::apps::display_name_for_class(&apps, &instance, &class) {
                Some(name) => name,
                None => {
                    let bare_title = !title.is_empty()
                        && title.chars().count() <= 24
                        && !title.contains(['/', '@', ':', '~'])
                        && !title.contains(" - ")
                        && !title.trim_end().ends_with('-');
                    if bare_title {
                        title
                    } else if !class.is_empty() {
                        markhor_core::apps::prettify_class(&class)
                    } else if !instance.is_empty() {
                        markhor_core::apps::prettify_class(&instance)
                    } else {
                        "App".into()
                    }
                }
            };
        self.refresh_app_menus();
    }

    /// Batch B: status items from the SWR cache — probes
    /// (nmcli/bluetoothctl/pactl forks inside markhor-core)
    /// run on a worker; the bar keeps showing the stale
    /// items and poll_caches swaps in the fresh set.
    fn refresh_status(&mut self) {
        self.items_cfg = load_panel_items();
        let cfg = self.items_cfg.clone();
        self.status_cache.refresh_if_stale(move || fetch_status_items(&cfg));
        self.apply_status_items();
    }

    /// Built-in status items + registered SNI indicators
    /// (r100fix1 tray host), one list for the bar.
    fn apply_status_items(&mut self) {
        let mut items = self.status_cache.get().cloned().unwrap_or_default();
        for sni in self.sni_items.lock().unwrap().iter() {
            items.push(StatusItem {
                kind: sni_kind(&sni.service, &sni.path),
                label: if sni.title.is_empty() {
                    sni.id.clone()
                } else {
                    sni.title.clone()
                },
                dim: false,
                off: false,
                sni: Some((sni.service.clone(), sni.path.clone(),
                           sni.icon_name.clone())),
                vol: None, muted: false, signal: None,
            });
        }
        self.status_items = items;
    }

    /// Force status + dropdown caches to revalidate (after
    /// an action changed backend state). Stale values stay
    /// on screen; nothing blocks.
    fn invalidate_hw_caches(&mut self) {
        self.status_cache.invalidate();
        self.wifi_cache.invalidate();
        self.bt_cache.invalidate();
        self.sound_cache.invalidate();
        self.refresh_status();
        self.refresh_hw_cache_for_open_menu();
    }

    fn refresh_hw_cache_for_open_menu(&mut self) {
        match self.dropdown_kind.as_deref() {
            Some("wifi") => { self.wifi_cache.refresh_if_stale(fetch_wifi_nets); }
            Some("bluetooth") => { self.bt_cache.refresh_if_stale(fetch_bt_devs); }
            Some("sound") => { self.sound_cache.refresh_if_stale(fetch_sound); }
            _ => {}
        }
    }

    /// Collect finished cache fetches + slider applies.
    /// Called every loop pass; redraws only on change.
    fn poll_caches(&mut self) {
        let mut bar_dirty = false;
        if self.status_cache.poll() {
            self.apply_status_items();
            bar_dirty = true;
        }
        // SNI indicators register/unregister asynchronously.
        let sig = self.sni_items.lock().unwrap().iter()
            .map(|i| format!("{}|{}|{}", i.service, i.icon_name, i.title))
            .collect::<Vec<_>>().join(";");
        if sig != self.sni_sig {
            self.sni_sig = sig;
            self.apply_status_items();
            bar_dirty = true;
        }
        let wifi_changed = self.wifi_cache.poll();
        let bt_changed = self.bt_cache.poll();
        let sound_changed = self.sound_cache.poll();
        for (key, pct, res) in self.slider_applier.poll_results() {
            match res {
                Ok(_) => panel_log("sound-volume", &format!("pct={} applied", pct)),
                Err(e) => {
                    panel_log("sound-volume", &format!("pct={} error {}", pct, e));
                    self.sound_cache.invalidate();
                    self.sound_cache.refresh_if_stale(fetch_sound);
                }
            }
            let _ = key;
        }
        if wifi_changed || bt_changed || sound_changed {
            // r300fix: icon state follows the fresh data,
            // not only the minute tick.
            self.status_cache.invalidate();
            self.refresh_status();
            bar_dirty = true;
        }
        if bar_dirty {
            self.draw_bar();
        }
        // Fresh data for the open status menu: rebuild it in
        // place from cache (no backend calls here).
        let kind = self.dropdown_kind.clone();
        let relevant = match kind.as_deref() {
            Some("wifi") => wifi_changed,
            Some("bluetooth") => bt_changed,
            Some("sound") => sound_changed,
            _ => false,
        };
        if relevant && self.menu_win.is_some() && self.drag_slider.is_none() {
            self.refresh_dropdown();
        }
    }

    fn build_menus_cached(&mut self) {
        // Owner #14: cached desktops (prewarm/PropertyNotify),
        // no get_property replies on the build/open path.
        let (n_desktops, cur_desktop) = self.desktops_cache;
        let key = format!("{}|{}|{}|{}|{}|{}|{}",
            self.active_win, self.active_name, self.active_desktop,
            self.theme.generation, n_desktops, cur_desktop,
            published_menus_fingerprint(&self.published));
        if key == self.menus_key && !self.menus.is_empty() {
            return;
        }
        self.menus_key = key;
        self.build_menus();
    }

    fn build_menus(&mut self) {
        let m = &self.theme.metrics;
        let mut x = m.panel_padding;
        let app = self.active_name.clone();
        let mut menus = Vec::new();
        // Logo: the Markhor mono head (original NXTSDEV
        // artwork, assets/logo/), theme-tinted at draw time.
        menus.push(Menu {
            title: "Markhor".into(),
            x,
            w: 34,
            items: vec![
                Item { label: "About Markhor".into(), action: "about".into(), enabled: true },
                Item { label: "-".into(), action: "".into(), enabled: false },
                Item { label: "System Settings…".into(), action: "settings".into(), enabled: true },
                Item { label: "Toggle Dark Mode".into(), action: "darkmode".into(), enabled: true },
                Item { label: "-".into(), action: "".into(), enabled: false },
                Item { label: "Lock Screen".into(), action: "lock".into(), enabled: true },
                Item { label: "Log Out…".into(), action: "logout".into(), enabled: true },
            ],
        });
        x += 34 + markhor_appkit::hw_async::spacing::SM;
        // Measure app-name width with a scratch surface.
        let mut surf = markhor_render::new_surface(4, 4);
        let ctx = cairo::Context::new(&surf).unwrap();
        let (aw, _) = markhor_render::text_size(&ctx, &m.font_family, m.panel_font_size, markhor_render::Weight::Bold, &app);
        drop(ctx);
        let _ = &mut surf;
        menus.push(Menu {
            title: app.clone(),
            x,
            w: aw as i32 + 16,
            items: vec![
                Item { label: format!("About {}", app), action: "about-app".into(), enabled: true },
                Item { label: "-".into(), action: "".into(), enabled: false },
                Item { label: "Settings…".into(), action: "settings".into(), enabled: true },
                Item { label: "-".into(), action: "".into(), enabled: false },
                // Item N5: Hide is real (markhor-wm minimises every
                // window of the app's process). Disabled only
                // with the desktop focused — there is no app to
                // hide; Quit below stays always-enabled (K2).
                Item { label: format!("Hide {}", app), action: "hide-app".into(), enabled: self.active_win != 0 },
                // R147 macOS app menu: Hide Others / Show All.
                Item { label: "Hide Others".into(), action: "hide-others".into(), enabled: self.active_win != 0 },
                Item { label: "Show All".into(), action: "show-all".into(), enabled: true },
                // Item K2: Quit is ALWAYS enabled and always real.
                // It used to be disabled whenever the desktop had
                // focus (active_win == 0, app shown as "Minder"),
                // which is exactly when the owner saw it greyed.
                // Dispatch terminates the app's process (see
                // dispatch "quit-app"); for Minder it stops
                // markhor-files. A permanently-dim Quit is a broken
                // look, not a state.
                Item { label: format!("Quit {}", app), action: "quit-app".into(), enabled: true },
            ],
        });
        x += aw as i32 + markhor_appkit::hw_async::spacing::LG
            + markhor_appkit::hw_async::spacing::XS;
        // Item N5: the focused app's published menus slot in
        // here (File/Edit/View/...), in published order. The
        // Window menu stays panel-owned (below) and a published
        // Help menu is placed after it, macOS-style. A published
        // menu titled like the app or "Window" is not duplicated.
        let published = self.published.clone();
        let mut help_menu: Option<(usize, &PubMenu)> = None;
        {
            let mut surf2 = markhor_render::new_surface(4, 4);
            let ctx2 = cairo::Context::new(&surf2).unwrap();
            for (mi, pm) in published.iter().enumerate() {
                if pm.title.eq_ignore_ascii_case("window") || pm.title == app {
                    continue;
                }
                if pm.title.eq_ignore_ascii_case("help") {
                    help_menu = Some((mi, pm));
                    continue;
                }
                let (tw, _) = markhor_render::text_size(&ctx2, &m.font_family, m.panel_font_size, markhor_render::Weight::Normal, &pm.title);
                let mw = tw as i32 + 16;
                menus.push(Menu {
                    title: pm.title.clone(),
                    x,
                    w: mw,
                    items: pm
                        .items
                        .iter()
                        .enumerate()
                        .map(|(ii, it)| Item {
                            label: it.label.clone(),
                            action: if it.label == "-" { String::new() } else { format!("pub:{}:{}", mi, ii) },
                            enabled: it.enabled,
                        })
                        .collect(),
                });
                x += mw + markhor_appkit::hw_async::spacing::XS;
            }
            drop(ctx2);
            let _ = &mut surf2;
        }
        // R75: desktop focus = Minder, Finder-style: File
        // and Go menus with real launches (was Minder/Window
        // only, sparse against every app menu bar).
        if self.active_win == 0 {
            let surf5 = markhor_render::new_surface(4, 4);
            let ctx5 = cairo::Context::new(&surf5).unwrap();
            for (title, items) in [
                ("File", vec![
                    Item { label: "New Minder Window".into(), action: "minder:home".into(), enabled: true },
                    Item { label: "-".into(), action: "".into(), enabled: false },
                    Item { label: "Open Desktop".into(), action: "minder:Desktop".into(), enabled: true },
                ]),
                ("Go", vec![
                    Item { label: "Home".into(), action: "minder:home".into(), enabled: true },
                    Item { label: "Desktop".into(), action: "minder:Desktop".into(), enabled: true },
                    Item { label: "Documents".into(), action: "minder:Documents".into(), enabled: true },
                    Item { label: "Downloads".into(), action: "minder:Downloads".into(), enabled: true },
                    Item { label: "Pictures".into(), action: "minder:Pictures".into(), enabled: true },
                    Item { label: "Music".into(), action: "minder:Music".into(), enabled: true },
                ]),
            ] {
                let (tw, _) = markhor_render::text_size(&ctx5, &m.font_family, m.panel_font_size, markhor_render::Weight::Normal, title);
                let mw = tw as i32 + 16;
                menus.push(Menu { title: title.into(), x, w: mw, items });
                x += mw + markhor_appkit::hw_async::spacing::XS;
            }
            drop(ctx5);
        }
        // Window menu: panel-owned, all real. Move to Space is
        // a flat item per Space (the dropdown has no submenu
        // support; the count/current come from the WM's own
        // _NET properties, so they are always truthful).
        let (n_desktops, cur_desktop) = self.desktops_cache;
        let mut win_items = vec![
            Item { label: "Close".into(), action: "win-close".into(), enabled: self.active_win != 0 },
            Item { label: "Minimise".into(), action: "win-min".into(), enabled: self.active_win != 0 },
            Item { label: "Zoom".into(), action: "win-zoom".into(), enabled: self.active_win != 0 },
            Item { label: "-".into(), action: "".into(), enabled: false },
            Item { label: "Tile Window to Left of Screen".into(), action: "win-tile-left".into(), enabled: self.active_win != 0 },
            Item { label: "Tile Window to Right of Screen".into(), action: "win-tile-right".into(), enabled: self.active_win != 0 },
            Item { label: "Tile Window to Top of Screen".into(), action: "win-tile-top".into(), enabled: self.active_win != 0 },
            Item { label: "Tile Window to Bottom of Screen".into(), action: "win-tile-bottom".into(), enabled: self.active_win != 0 },
        ];
        if n_desktops > 1 && self.active_win != 0 {
            win_items.push(Item { label: "-".into(), action: "".into(), enabled: false });
            for d in 0..n_desktops {
                if d != cur_desktop {
                    win_items.push(Item {
                        label: format!("Move to Place {}", d + 1),
                        action: format!("win-move-space:{}", d),
                        enabled: true,
                    });
                }
            }
        }
        // The Window title is MEASURED like every other title
        // (v0.0.14 P10: a fixed 64px slot made "Window" and
        // "Help" run together at larger text sizes).
        let win_w = {
            let mut surf4 = markhor_render::new_surface(4, 4);
            let ctx4 = cairo::Context::new(&surf4).unwrap();
            let (tw, _) = markhor_render::text_size(&ctx4, &m.font_family, m.panel_font_size, markhor_render::Weight::Normal, "Window");
            drop(ctx4);
            let _ = &mut surf4;
            tw as i32 + 16
        };
        menus.push(Menu { title: "Window".into(), x, w: win_w, items: win_items });
        x += win_w + 2;
        if let Some((mi, pm)) = help_menu {
            let mut surf3 = markhor_render::new_surface(4, 4);
            let ctx3 = cairo::Context::new(&surf3).unwrap();
            let (tw, _) = markhor_render::text_size(&ctx3, &m.font_family, m.panel_font_size, markhor_render::Weight::Normal, &pm.title);
            drop(ctx3);
            let _ = &mut surf3;
            let mw = tw as i32 + 16;
            menus.push(Menu {
                title: pm.title.clone(),
                x,
                w: mw,
                items: pm
                    .items
                    .iter()
                    .enumerate()
                    .map(|(ii, it)| Item {
                        label: it.label.clone(),
                        action: if it.label == "-" { String::new() } else { format!("pub:{}:{}", mi, ii) },
                        enabled: it.enabled,
                    })
                    .collect(),
            });
        }
        self.menus = menus;
    }

    /// Retained-mode bar (v0.0.36): three disjoint nodes —
    /// background/menus, status (status labels + Control Hub
    /// + Moonlight buttons), clock — partitioning the bar width
    /// so each node raster is the exact bar slice (backdrop +
    /// fill + content) and compositing is pixel-identical to
    /// the old whole-bar draw. A clock tick repaints and
    /// presents only the clock node; a focus change only the
    /// menus node. Node ids: 1 menus, 2 status, 3 clock.
    /// Owner 2026-12-30: vertical (left/right) bar. Menus
    /// stack from the top with rotated titles (Xfce-style),
    /// status/CC/Moonlight/clock stack at the bottom.
    /// Menu/status rects are along-axis (y), same fields the
    /// horizontal bar uses for x.
    fn draw_bar_vertical(&mut self) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let mon = markhor_x11::primary_monitor(&self.conn, self.screen);
        let sh = mon.h;
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let pos = self.pos();
        let thick = self.thickness();
        let comp_off = markhor_x11::comp_off(&self.conn, self.root);
        let bar_alpha = m.effective_panel_alpha(t.colors.surface_alpha);
        let bar_col = bar_colour(
            t.colors.c(&t.colors.surface), bar_alpha, comp_off,
            if comp_off && bar_alpha < 1.0 {
                markhor_theme::desktop_wallpaper_path(&t)
                    .and_then(|p| markhor_render::image_average_rgb(&p))
                    .or_else(|| {
                        let c = t.colors.c(&t.colors.wallpaper_fallback);
                        Some((c.0, c.1, c.2))
                    })
            } else { None });

        // Bottom stack layout (along-axis y).
        let mut ry = sh - m.panel_padding;
        let clock_h = 48;
        ry -= clock_h;
        self.clock_rect = (ry, clock_h);
        let clock_y = ry;
        if self.items_cfg.spotlight {
            ry -= 36;
        }
        self.spot_rect = if self.items_cfg.spotlight { (ry, 36) } else { (ry, 0) };
        let spot_y = ry;
        if self.items_cfg.control_center {
            ry -= 40;
        }
        self.cc_rect = if self.items_cfg.control_center { (ry, 40) } else { (ry, 0) };
        let cc_y = ry;
        self.status_rects.clear();
        let mut status_draw: Vec<(i32, i32, String, String, bool, bool, Option<String>, Option<i32>, bool, Option<i32>)> = Vec::new();
        for item in self.status_items.iter().rev() {
            let ih = if item.kind == "battery" { 44 } else { 36 };
            ry -= ih;
            self.status_rects.push((ry, ih, item.kind.to_string()));
            status_draw.push((ry, ih, item.label.clone(), item.kind.clone(), item.dim, item.off, item.sni.as_ref().map(|s| s.2.clone()), item.vol, item.muted, item.signal));
        }
        self.menus_limit = ry.max(0);

        let version = {
            let mut v = VersionBuilder::new();
            v.u64(self.theme.generation).bool(comp_off)
                .i32(thick).i32(sh).str(pos.name())
                .f64(bar_col.0).f64(bar_col.1).f64(bar_col.2).f64(bar_col.3)
                .i64(self.open_menu.map(|i| i as i64).unwrap_or(-1))
                .str(self.dropdown_kind.as_deref().unwrap_or(""))
                .str(&self.clock)
                .bool(self.items_cfg.spotlight).bool(self.items_cfg.control_center);
            for menu in &self.menus {
                v.str(&menu.title).i32(menu.x).i32(menu.w);
            }
            for (y, _h, label, kind, dim, off, icon, vol, muted, signal) in &status_draw {
                v.i32(*y).str(label).str(kind).bool(*dim).bool(*off)
                    .str(icon.as_deref().unwrap_or(""))
                    .i32(vol.unwrap_or(-1)).bool(*muted)
                    .i32(signal.unwrap_or(-1));
            }
            v.finish()
        };
        let specs = [NodeSpec::new(1, Bounds::new(0, 0, thick, sh), version)];
        let menus = self.menus.clone();
        let glyphs = &mut self.glyphs;
        let icons = &mut self.icons;
        let open_menu = self.open_menu;
        let clock = self.clock.clone();
        let show_cc = self.items_cfg.control_center;
        let show_spot = self.items_cfg.spotlight;
        let open_kind = self.dropdown_kind.clone();
        let conn = &self.conn;
        let win = self.win;
        self.scene.frame(conn, win, thick, sh, &specs, &mut |_id, ctx, _nw, _nh| {
            markhor_render::set(ctx, bar_col);
            ctx.rectangle(0.0, 0.0, thick as f64, sh as f64);
            let _ = ctx.fill();
            markhor_render::set(ctx, t.colors.c(&t.colors.border).with_alpha(0.5));
            let border_x = if pos == PanelPos::Left { thick as f64 - 1.0 } else { 0.0 };
            ctx.rectangle(border_x, 0.0, 1.0, sh as f64);
            let _ = ctx.fill();
            let text = t.colors.c(&t.colors.text);
            // Menus from the top, titles rotated.
            for (i, menu) in menus.iter().enumerate() {
                if open_menu == Some(i) {
                    markhor_render::fill_rounded(
                        ctx, 3.0, menu.x as f64 - 4.0,
                        thick as f64 - 6.0, menu.w as f64,
                        m.selection_radius,
                        t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA),
                    );
                }
                if i == 0 {
                    let ls = (thick as f64 - 12.0).clamp(14.0, 28.0);
                    let lx = (thick as f64 - ls) / 2.0;
                    let ly = menu.x as f64 + (menu.w as f64 - ls) / 2.0;
                    if !markhor_render::draw_logo_mono(ctx, lx, ly, ls, text) {
                        ctx.arc(thick as f64 / 2.0, menu.x as f64 + menu.w as f64 / 2.0,
                            ls / 2.0, 0.0, std::f64::consts::TAU);
                        markhor_render::set(ctx, t.colors.c(&t.colors.accent));
                        let _ = ctx.fill();
                    }
                } else {
                    let weight = if i == 1 { markhor_render::Weight::Bold } else { markhor_render::Weight::Normal };
                    ctx.save().unwrap();
                    ctx.translate(thick as f64 / 2.0, menu.x as f64 + menu.w as f64 / 2.0);
                    // Left bar reads bottom-to-top, right bar
                    // top-to-bottom (Xfce convention).
                    ctx.rotate(if pos == PanelPos::Left {
                        -std::f64::consts::FRAC_PI_2
                    } else {
                        std::f64::consts::FRAC_PI_2
                    });
                    markhor_render::draw_text_box_vcenter(
                        ctx, -(menu.w as f64) / 2.0, -(thick as f64) / 2.0,
                        menu.w as f64, thick as f64,
                        &m.font_family, m.panel_font_size, weight, text,
                        &menu.title, true,
                    );
                    ctx.restore().unwrap();
                }
            }
            // Status items stacked.
            for (y, ih, label, kind, dim, off, icon, vol, muted, signal) in &status_draw {
                if open_kind.as_deref() == Some(kind.as_str()) {
                    markhor_render::fill_rounded(
                        ctx, 3.0, *y as f64 + 2.0,
                        thick as f64 - 6.0, (*ih - 4) as f64,
                        m.selection_radius,
                        t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA),
                    );
                }
                let glyph = match kind.as_str() {
                    "bluetooth" => "lucide:bluetooth",
                    "sound" => sound_glyph(*vol, *muted),
                    _ => "lucide:battery-medium",
                };
                let col = if *dim { text.with_alpha(m.disabled_alpha) } else { text };
                let gx = (thick as f64 - 16.0) / 2.0;
                if let Some(icon_name) = icon {
                    if !icon_name.is_empty() {
                        icons.draw_icon_app(ctx, icon_name, label, "",
                            gx, *y as f64 + (*ih as f64 - 16.0) / 2.0, 16.0);
                    } else {
                        glyphs.draw(ctx, "lucide:circle-dot", gx,
                            *y as f64 + (*ih as f64 - 16.0) / 2.0, 16.0, col);
                    }
                } else if kind == "battery" {
                    glyphs.draw(ctx, glyph, gx, *y as f64 + 4.0, 16.0, col);
                    markhor_render::draw_text_box_vcenter(
                        ctx, 0.0, *y as f64 + 22.0, thick as f64, 18.0,
                        &m.font_family, m.small_font_size,
                        markhor_render::Weight::Normal, col, label, true,
                    );
                } else if kind == "wifi" {
                    let gy = *y as f64 + (*ih as f64 - 16.0) / 2.0;
                    draw_wifi_icon(ctx, gx, gy,
                        wifi_arcs(*signal, !*dim && !*off), col);
                    if status_off_slash(kind, *off) {
                        draw_off_slash(ctx, gx, gy, col);
                    }
                } else {
                    glyphs.draw(ctx, glyph, gx, *y as f64 + (*ih as f64 - 16.0) / 2.0, 16.0, col);
                    if status_off_slash(kind, *off) {
                        draw_off_slash(ctx, gx, *y as f64 + (*ih as f64 - 16.0) / 2.0, col);
                    }
                }
            }
            if show_cc {
                draw_control_icon(ctx, thick as f64 / 2.0,
                    cc_y as f64 + 20.0, text);
            }
            if show_spot {
                draw_spotlight_icon(ctx, thick as f64 / 2.0,
                    spot_y as f64 + 18.0, text);
            }
            // Clock stacked HH / MM.
            let (hh, mm) = clock_hh_mm(&clock);
            markhor_render::draw_text_box_vcenter(
                ctx, 0.0, clock_y as f64 + 2.0, thick as f64, 22.0,
                &m.font_family, m.panel_font_size,
                markhor_render::Weight::Semibold, text, &hh, true,
            );
            markhor_render::draw_text_box_vcenter(
                ctx, 0.0, clock_y as f64 + 24.0, thick as f64, 22.0,
                &m.font_family, m.panel_font_size,
                markhor_render::Weight::Semibold, text, &mm, true,
            );
        });
    }

    fn draw_bar(&mut self) {
        if self.pos().vertical() {
            self.draw_bar_vertical();
            return;
        }
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        // R166: bar length is the primary monitor, not the
        // whole screen — right-side items were laid out at
        // screen width inside a monitor-width window and
        // never visible on multi-monitor.
        let mon = markhor_x11::primary_monitor(&self.conn, self.screen);
        let sw = mon.w;
        let sh = mon.h;
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let h = m.panel_height;
        let comp_off = markhor_x11::comp_off(&self.conn, self.root);
        // v0.0.53: no wallpaper backdrop slice comp-off (stale
        // strip class); the bar fills opaque instead.
        let wallpaper: Option<std::path::PathBuf> = None;

        // Right-side layout first (measured, not drawn), in the
        // exact order/geometry the old draw used.
        let mut scratch = markhor_render::new_surface(4, 4);
        let sctx = cairo::Context::new(&scratch).unwrap();
        let clock_w = {
            let (tw, _) = markhor_render::text_size(&sctx, &m.font_family, m.panel_font_size, markhor_render::Weight::Semibold, &self.clock);
            tw as i32 + 12
        };
        let mut rx = sw - m.panel_padding;
        rx -= clock_w;
        let clock_x = rx;
        self.clock_rect = (rx, clock_w);
        if self.items_cfg.spotlight {
            rx -= 32;
        }
        self.spot_rect = if self.items_cfg.spotlight { (rx, 32) } else { (rx, 0) };
        let spot_rx = rx;
        if self.items_cfg.control_center {
            rx -= 32;
        }
        self.cc_rect = if self.items_cfg.control_center { (rx, 32) } else { (rx, 0) };
        let cc_rx = rx;
        self.status_rects.clear();
        // v0.0.53: macOS status items are glyphs, not text
        // labels ("Wi-Fi"/"Sound" read as unfinished); battery
        // keeps its percentage beside the battery glyph.
        // v0.0.213: Bluetooth joins the row; dim items are
        // the real off/muted/not-connected state.
        let mut status_draw: Vec<(i32, i32, String, String, bool, bool, Option<String>, Option<i32>, bool, Option<i32>)> = Vec::new(); // (x, w, label, kind, dim)
        for item in self.status_items.iter().rev() {
            // r300fix batch2: one slot width for every
            // glyph item (32), glyph centred in it —
            // mixed 36/40/36 slots with left-offset
            // glyphs read as overlapping/uneven.
            let tw = if item.kind == "battery" {
                let (tw, _) = markhor_render::text_size(&sctx, &m.font_family, m.small_font_size + 1.0, markhor_render::Weight::Normal, &item.label);
                tw as i32 + 16 + 12
            } else {
                32
            };
            rx -= tw;
            self.status_rects.push((rx, tw, item.kind.to_string()));
            status_draw.push((rx, tw, item.label.clone(), item.kind.clone(), item.dim, item.off, item.sni.as_ref().map(|s| s.2.clone()), item.vol, item.muted, item.signal));
        }
        drop(sctx);
        let _ = &mut scratch;
        // Partition: menus [0, right_start), status
        // [right_start, clock_x), clock [clock_x, sw).
        let clock_x = clock_x.clamp(0, sw);
        let right_start = rx.clamp(0, clock_x);
        self.menus_limit = right_start;

        // Versions: every input the pixels depend on. Theme
        // generation covers theme+metrics reloads; comp-off and
        // the wallpaper path cover the backdrop slice.
        // S5-029 + S14-024: comp-off opacity blends toward
        // the wallpaper average (Dock rule), never a
        // forced-opaque dead control — for an explicit
        // Menu bar opacity AND for Theme (the theme's
        // surface_alpha). A solid/gradient wallpaper has
        // no image to average; blend toward the theme's
        // wallpaper_fallback colour so the control still
        // moves instead of silently going opaque.
        let bar_alpha = m.effective_panel_alpha(t.colors.surface_alpha);
        let bar_col = bar_colour(
            t.colors.c(&t.colors.surface), bar_alpha, comp_off,
            if comp_off && bar_alpha < 1.0 {
                markhor_theme::desktop_wallpaper_path(&t)
                    .and_then(|p| markhor_render::image_average_rgb(&p))
                    .or_else(|| {
                        let c = t.colors.c(&t.colors.wallpaper_fallback);
                        Some((c.0, c.1, c.2))
                    })
            } else { None });
        let common = {
            let mut v = VersionBuilder::new();
            v.u64(self.theme.generation).bool(comp_off).i32(sw).i32(h).str(self.pos().name())
                .f64(bar_col.0).f64(bar_col.1).f64(bar_col.2).f64(bar_col.3);
            v.str(wallpaper.as_deref().and_then(|p| p.to_str()).unwrap_or(""));
            v.finish()
        };
        let menus_version = {
            let mut v = VersionBuilder::new();
            v.u64(common).i64(self.open_menu.map(|i| i as i64).unwrap_or(-1));
            for menu in &self.menus {
                v.str(&menu.title).i32(menu.x).i32(menu.w);
            }
            v.finish()
        };
        let status_version = {
            let mut v = VersionBuilder::new();
            v.u64(common)
                .bool(self.items_cfg.spotlight)
                .bool(self.items_cfg.control_center)
                .str(self.dropdown_kind.as_deref().unwrap_or(""));
            for (x, _w, label, kind, dim, off, icon, vol, muted, signal) in &status_draw {
                v.i32(x - right_start).str(label).str(kind).bool(*dim).bool(*off)
                    .str(icon.as_deref().unwrap_or(""))
                    .i32(vol.unwrap_or(-1)).bool(*muted)
                    .i32(signal.unwrap_or(-1));
            }
            v.i32(spot_rx - right_start).i32(cc_rx - right_start);
            v.finish()
        };
        let clock_version = {
            let mut v = VersionBuilder::new();
            v.u64(common).str(&self.clock).bool(self.items_cfg.spotlight);
            v.finish()
        };

        let specs = [
            NodeSpec::new(1, Bounds::new(0, 0, right_start, h), menus_version),
            NodeSpec::new(2, Bounds::new(right_start, 0, clock_x - right_start, h), status_version),
            NodeSpec::new(3, Bounds::new(clock_x, 0, sw - clock_x, h), clock_version),
        ];

        let pos = self.pos();
        let menus = self.menus.clone();
        let glyphs = &mut self.glyphs;
        let icons = &mut self.icons;
        let open_menu = self.open_menu;
        let clock = self.clock.clone();
        let show_cc = self.items_cfg.control_center;
        let show_spot = self.items_cfg.spotlight;
        let open_kind = self.dropdown_kind.clone();
        let conn = &self.conn;
        let win = self.win;
        self.scene.frame(conn, win, sw, h, &specs, &mut |id, ctx, node_w, _node_h| {
            let node_x = specs.iter().find(|s| s.id == id).map(|s| s.bounds.x).unwrap_or(0);
            // Bar background slice (item P1 backdrop + fill +
            // bottom border), painted in node-local coords.
            if let Some(p) = &wallpaper {
                markhor_render::paint_wallpaper_region(ctx, p, sw, sh as i32, node_x, 0, node_w, h);
            }
            markhor_render::set(ctx, bar_col);
            ctx.rectangle(0.0, 0.0, node_w as f64, h as f64);
            let _ = ctx.fill();
            let border_y = if pos == PanelPos::Bottom { 0.0 } else { h as f64 - 1.0 };
            markhor_appkit::draw_hairline_h(ctx, 0.0, border_y, node_w as f64, &t);
            // Content in bar coordinates.
            ctx.translate(-node_x as f64, 0.0);
            let text = t.colors.c(&t.colors.text);
            match id {
                1 => {
                    // Item M1: every bar label is ink-centred in
                    // the bar height from measured extents.
                    for (i, menu) in menus.iter().enumerate() {
                        if open_menu == Some(i) {
                            markhor_render::fill_rounded(
                                ctx,
                                menu.x as f64 - 4.0,
                                3.0,
                                menu.w as f64,
                                h as f64 - 6.0,
                                m.selection_radius,
                                t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA),
                            );
                        }
                        if i == 0 {
                            // Markhor mono logo, tinted with the
                            // bar text token (drawn fallback: an
                            // accent circle if the asset is absent).
                            let ls = (h as f64 - 6.0).max(14.0);
                            if !markhor_render::draw_logo_mono(ctx, menu.x as f64 + 2.0, (h as f64 - ls) / 2.0, ls, text) {
                                ctx.arc(menu.x as f64 + 2.0 + ls / 2.0, h as f64 / 2.0, ls / 2.0, 0.0, std::f64::consts::TAU);
                                markhor_render::set(ctx, t.colors.c(&t.colors.accent));
                                let _ = ctx.fill();
                            }
                        } else {
                            let weight = if i == 1 { markhor_render::Weight::Bold } else { markhor_render::Weight::Normal };
                            markhor_render::draw_text_vcenter(ctx, menu.x as f64 + 8.0, 0.0, h as f64, &m.font_family, m.panel_font_size, weight, text, &menu.title);
                        }
                    }
                }
                2 => {
                    // Spotlight + Control Hub marks,
                    // centred in their 32px slots, drawn
                    // vectorially at macOS weight (owner
                    // items 6 + top-icons: generic thin
                    // search glyph / odd sliders-moon).
                    if show_spot {
                        draw_spotlight_icon(ctx,
                            spot_rx as f64 + 16.0, h as f64 / 2.0, text);
                    }
                    if show_cc {
                        draw_control_icon(ctx,
                            cc_rx as f64 + 16.0, h as f64 / 2.0, text);
                    }
                    for (x, w2, label, kind, dim, off, icon, vol, muted, signal) in &status_draw {
                        // Open-dropdown highlight, same pill as
                        // an open left menu title.
                        if open_kind.as_deref() == Some(kind.as_str()) {
                            markhor_render::fill_rounded(
                                ctx,
                                *x as f64 + 2.0,
                                3.0,
                                (*w2 - 4) as f64,
                                h as f64 - 6.0,
                                m.selection_radius,
                                t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA),
                            );
                        }
                        let glyph = match kind.as_str() {
                            "bluetooth" => "lucide:bluetooth",
                            "sound" => sound_glyph(*vol, *muted),
                            _ => "lucide:battery-medium",
                        };
                        let col = if *dim { text.with_alpha(m.disabled_alpha) } else { text };
                        // Glyph ink centred in the bar and
                        // in its slot (item 20).
                        let gy = (h as f64 - 16.0) / 2.0;
                        let gx = *x as f64 + (*w2 as f64 - 16.0) / 2.0;
                        if let Some(icon_name) = icon {
                            if !icon_name.is_empty() {
                                icons.draw_icon_app(ctx, icon_name, label, "",
                                    gx, gy, 16.0);
                            } else {
                                glyphs.draw(ctx, "lucide:circle-dot",
                                    gx, gy, 16.0, col);
                            }
                        } else if kind == "battery" {
                            markhor_render::draw_text_vcenter(ctx, *x as f64 + 6.0, 0.0, h as f64, &m.font_family, m.small_font_size + 1.0, markhor_render::Weight::Normal, col, label);
                            let (tw, _) = markhor_render::text_size(ctx, &m.font_family, m.small_font_size + 1.0, markhor_render::Weight::Normal, label);
                            glyphs.draw(ctx, glyph, *x as f64 + 10.0 + tw, gy, 16.0, col);
                        } else if kind == "wifi" {
                            draw_wifi_icon(ctx, gx, gy,
                                wifi_arcs(*signal, !*dim && !*off), col);
                            if status_off_slash(kind, *off) {
                                draw_off_slash(ctx, gx, gy, col);
                            }
                        } else {
                            glyphs.draw(ctx, glyph, gx, gy, 16.0, col);
                            if status_off_slash(kind, *off) {
                                draw_off_slash(ctx, gx, gy, col);
                            }
                        }
                    }
                }
                _ => {
                    markhor_render::draw_text_vcenter(ctx, clock_x as f64 + 6.0, 0.0, h as f64, &m.font_family, m.panel_font_size, markhor_render::Weight::Semibold, text, &clock);
                }
            }
        });
    }

    fn open_dropdown(&mut self, idx: usize) {
        // Owner #14: open INSTANTLY from the menus built on
        // the last focus/theme change. The old path blocked
        // the click on refresh_app_menus (window_class +
        // apps scan + property fetch replies) and
        // build_menus_cached (two more property replies)
        // before anything painted — the "menu options load
        // after a very long delay" verdict. Freshness is
        // kept by scheduling the re-read for the next loop
        // pass and rebuilding the open dropdown in place if
        // the published menus actually changed
        // (apply_pending_menu_refresh).
        let started = std::time::Instant::now();
        if self.menus.is_empty() {
            self.build_menus_cached();
        }
        let Some(menu) = self.menus.get(idx).cloned() else { return };
        self.open_menu = Some(idx);
        self.show_dropdown(menu, None);
        self.menu_refresh_pending = true;
        println!("PANEL_MENU_CLICK_MS kind=app ms={}", started.elapsed().as_millis());
    }

    /// Owner #14: post-open freshness pass (loop tick, menu
    /// already painted). Re-reads the app's published menus;
    /// if the open menu's items changed, swaps them in and
    /// resizes in place — no close/reopen flicker.
    fn apply_pending_menu_refresh(&mut self) {
        if !self.menu_refresh_pending {
            return;
        }
        self.menu_refresh_pending = false;
        let started = std::time::Instant::now();
        self.refresh_app_menus();
        self.build_menus_cached();
        if let (Some(idx), Some(open)) = (self.open_menu, self.dropdown.clone()) {
            if let Some(fresh) = self.menus.get(idx).cloned() {
                let changed = fresh.items.len() != open.items.len()
                    || fresh.items.iter().zip(open.items.iter())
                        .any(|(a, b)| a.label != b.label || a.action != b.action || a.enabled != b.enabled);
                if changed && self.menu_win.is_some() {
                    println!("PANEL_MENU_REFRESH_APPLIED idx={} items={}", idx, fresh.items.len());
                    self.dropdown = Some(fresh);
                    self.resize_dropdown();
                }
            }
        }
        println!("PANEL_MENU_REFRESH_MS ms={}", started.elapsed().as_millis());
    }

    /// Resize/repaint the open dropdown to its current
    /// menu snapshot (shared by status refresh + app-menu
    /// refresh).
    fn resize_dropdown(&mut self) {
        let Some(menu) = self.dropdown.clone() else { return };
        let Some((w, h, _c, _v, max_scroll)) = self.dropdown_geom_for(&menu) else { return };
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        self.dropdown = Some(menu);
        self.menu_scroll = self.menu_scroll.clamp(0, max_scroll);
        if let Some(win) = self.menu_win {
            let mg = self.menu_mg;
            let along = self.dropdown.as_ref().map(|m| m.x).unwrap_or(0);
            let _ = (sw, sh);
            let mon = markhor_x11::primary_monitor(&self.conn, self.screen);
            let (card_x, card_y) = dropdown_card_pos(
                self.pos(), along, w, h, mon, self.thickness());
            let _ = self.conn.configure_window(
                win,
                &ConfigureWindowAux::new()
                    .x(card_x - mg)
                    .y(card_y - mg)
                    .width((w + 2 * mg) as u32)
                    .height((h + 2 * mg) as u32),
            );
            self.menu_rect = (card_x - mg, card_y - mg, w + 2 * mg, h + 2 * mg);
            self.menu_scene.invalidate_all();
        }
        let n = self.dropdown.as_ref().map(|m| m.items.len()).unwrap_or(0);
        if self.menu_hover >= n as i32 {
            self.menu_hover = n as i32 - 1;
        }
        self.draw_dropdown();
    }

    /// v0.0.213: left-click on a status item opens its
    /// working dropdown (Wi-Fi/Bluetooth/Sound/Battery).
    fn open_status_menu(&mut self, kind: &str) {
        if !is_status_menu_kind(kind) {
            return;
        }
        // Owner #14: from prewarmed SWR cache; timing logged
        // click-to-painted, not just show_dropdown's share.
        let started = std::time::Instant::now();
        let menu = self.build_status_menu(kind);
        self.open_menu = None;
        panel_log("open-menu", &format!("kind={} items={}", kind, menu.items.len()));
        self.show_dropdown(menu, Some(kind.to_string()));
        println!("PANEL_MENU_CLICK_MS kind={} ms={}", kind, started.elapsed().as_millis());
    }

    /// Build a status dropdown INSTANTLY from cache
    /// (Batch B): stale data shows immediately, a worker
    /// revalidates, poll_caches rebuilds in place when fresh
    /// data lands. First-ever open shows a scanning row
    /// instead of freezing on nmcli/bluetoothctl/pactl.
    fn build_status_menu(&mut self, kind: &str) -> Menu {
        let x = self
            .status_rects
            .iter()
            .find(|(_, _, k)| k == kind)
            .map(|(rx, _, _)| *rx)
            .unwrap_or(0);
        let items = match kind {
            "wifi" => {
                self.wifi_cache.refresh_if_stale(fetch_wifi_nets);
                let data = if self.wifi_cache.get().is_some() {
                    MenuData::Ready
                } else if self.wifi_cache.timed_out {
                    MenuData::TimedOut
                } else {
                    MenuData::Loading
                };
                self.wifi_nets = self.wifi_cache.get().cloned().unwrap_or_default();
                let on = self.wifi_nets.iter().any(|n| n.active) || !self.wifi_nets.is_empty();
                wifi_menu_items_state(on, &self.wifi_nets, data)
            }
            "bluetooth" => {
                self.bt_cache.refresh_if_stale(fetch_bt_devs);
                let data = if self.bt_cache.get().is_some() {
                    MenuData::Ready
                } else if self.bt_cache.timed_out {
                    MenuData::TimedOut
                } else {
                    MenuData::Loading
                };
                let (devs, powered) = self.bt_cache.get().cloned()
                    .unwrap_or_default();
                self.bt_devs = devs;
                let on = powered.unwrap_or_else(|| {
                    self.bt_devs.iter().any(|d| d.connected) || !self.bt_devs.is_empty()
                });
                bt_menu_items_state(on, &self.bt_devs, data)
            }
            "sound" => {
                self.sound_cache.refresh_if_stale(fetch_sound);
                let data = if self.sound_cache.get().is_some() {
                    MenuData::Ready
                } else if self.sound_cache.timed_out {
                    MenuData::TimedOut
                } else {
                    MenuData::Loading
                };
                let (volume, muted, sinks, mic) = self.sound_cache.get().cloned()
                    .unwrap_or_else(|| (
                        // Slider renders instantly at the
                        // last-known position while pactl
                        // revalidates in the background.
                        markhor_appkit::hw_async::last_known_slider("volume"),
                        false, Vec::new(), None));
                self.sinks = sinks;
                sound_menu_items_mic(volume, muted, &self.sinks, data, mic)
            }
            _ => {
                // Owner #14: battery from the prewarmed cache,
                // no sysfs probe on menu open.
                let (pct, status) = self.battery_cache.clone();
                battery_menu_items(pct.max(0), &status)
            }
        };
        Menu { title: kind.to_string(), x, w: 0, items }
    }

    /// Rebuild the open status menu in place after an action
    /// (toggle/connect/mute/sink/volume), resizing the
    /// window when the card size changed.
    fn refresh_dropdown(&mut self) {
        let Some(kind) = self.dropdown_kind.clone() else { return };
        if self.menu_win.is_none() {
            return;
        }
        let old_x = self.dropdown.as_ref().map(|m| m.x).unwrap_or(0);
        let mut menu = self.build_status_menu(&kind);
        menu.x = old_x;
        let Some((w, h, _content_h, _view_h, max_scroll)) = self.dropdown_geom_for(&menu) else { return };
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        self.dropdown = Some(menu);
        self.menu_scroll = self.menu_scroll.clamp(0, max_scroll);
        if let Some(win) = self.menu_win {
            let mg = self.menu_mg;
            let along = self.dropdown.as_ref().map(|m| m.x).unwrap_or(0);
            let _ = (sw, sh);
            let mon = markhor_x11::primary_monitor(&self.conn, self.screen);
            let (card_x, card_y) = dropdown_card_pos(
                self.pos(), along, w, h, mon, self.thickness());
            let _ = self.conn.configure_window(
                win,
                &ConfigureWindowAux::new()
                    .x(card_x - mg)
                    .y(card_y - mg)
                    .width((w + 2 * mg) as u32)
                    .height((h + 2 * mg) as u32),
            );
            self.menu_rect = (card_x - mg, card_y - mg, w + 2 * mg, h + 2 * mg);
            self.menu_scene.invalidate_all();
        }
        let n = self.dropdown.as_ref().map(|m| m.items.len()).unwrap_or(0);
        if self.menu_hover >= n as i32 {
            self.menu_hover = n as i32 - 1;
        }
        self.draw_dropdown();
    }

    fn show_dropdown(&mut self, menu: Menu, kind: Option<String>) {
        // Phase 3 acceptance: menu open < 100 ms from click,
        // from cache. Measured on every open, logged, so the
        // claim is checkable in a session log (PANEL_MENU_OPEN_MS).
        let open_started = std::time::Instant::now();
        // close_dropdown clears open_menu; the caller set it
        // for a left menu (bar highlight + toggle-close).
        let keep_open = self.open_menu;
        self.close_dropdown();
        self.open_menu = keep_open;
        // R5: remember who had the keyboard (close_dropdown
        // just handed it back when switching menus).
        self.prev_focus = self.conn.get_input_focus().ok()
            .and_then(|c| c.reply().ok()).map(|r| r.focus)
            .filter(|f| *f != 0 && *f != self.root);
        let Some((w, h, content_h, view_h, max_scroll)) = self.dropdown_geom_for(&menu) else { return };
        // Card anchored to the bar edge for the panel
        // position (below top / above bottom / beside
        // left/right), clamped on-screen.
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let _ = (sw, sh);
        let mon = markhor_x11::primary_monitor(&self.conn, self.screen);
        let (card_x, card_y) = dropdown_card_pos(
            self.pos(), menu.x, w, h, mon, self.thickness());
        // Item K1: window = card + popup margin on every side.
        let mg = markhor_render::popup_margin_live(&self.theme.metrics, markhor_x11::comp_off(&self.conn, self.root));
        self.menu_mg = mg;
        self.popup_epoch = markhor_x11::bump_popup_epoch(&self.conn, self.root, &self.atoms);
        // v0.0.151: comp-off surface background pixel (no
        // transparent-black first frame; see markhor-control).
        let win = markhor_x11::create_argb_window_bg(
            &self.conn,
            self.screen,
            self.root,
            (card_x - mg) as i16,
            (card_y - mg) as i16,
            (w + 2 * mg) as u16,
            (h + 2 * mg) as u16,
            self.visual,
            self.colormap,
            EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION | EventMask::EXPOSURE | EventMask::KEY_PRESS,
            true,
            if mg == 0 { 0xff00_0000 | self.theme.theme.colors.surface_pixel() } else { 0 },
        )
        .expect("menu window");
        let _ = self.conn.map_window(win);
        let _ = self.conn.set_input_focus(InputFocus::PARENT, win, Time::CURRENT_TIME);
        // Item P8: hold the pointer while the menu is open, so a
        // click anywhere reaches us and dismisses (consumed, as
        // on macOS) instead of leaking to the window beneath.
        self.menu_rect = (card_x - mg, card_y - mg, w + 2 * mg, h + 2 * mg);
        self.grabbed = markhor_x11::grab_popup_pointer(&self.conn, win);
        markhor_core::log("markhor-panel", &format!("PANEL_MENU_GEOM win={} card_x={} card_y={} card_w={} card_h={} mg={} content_h={} view_h={} max_scroll={}", win, card_x, card_y, w, h, mg, content_h, view_h, max_scroll));
        println!("PANEL_MENU_GEOM card_x={} card_y={} card_w={} card_h={} content_h={} view_h={} max_scroll={}", card_x, card_y, w, h, content_h, view_h, max_scroll);
        self.dropdown = Some(menu);
        self.dropdown_kind = kind;
        self.menu_win = Some(win);
        self.menu_hover = -1;
        self.menu_scroll = 0;
        self.menu_sb_drag = None;
        self.menu_last_scroll = std::time::Instant::now();
        // Batch B: keymap snapshot once, not per open.
        if self.keymap.is_none() {
            self.keymap = markhor_appkit::Keymap::load(&self.conn);
        }
        self.drag_slider = None;
        let entrance = markhor_appkit::Entrance::new_perf(&self.theme.metrics, markhor_appkit::MotionKind::Menu, self.theme.metrics.reduced_performance(markhor_x11::comp_off(&self.conn, self.root)));
        println!("ENTRANCE kind=menu dur_ms={}", entrance.duration_ms());
        self.menu_entrance = Some(entrance);
        // New window every open: retained rasters and the
        // block-diff baseline belong to the old window.
        self.menu_scene.invalidate_all();
        self.menu_prev_alpha = 1.0;
        self.draw_dropdown();
        self.draw_bar();
        println!("PANEL_MENU_OPEN_MS kind={} ms={}",
                 self.dropdown_kind.as_deref().unwrap_or("app"),
                 open_started.elapsed().as_millis());
    }

    /// Item P7: right-click menu for the bar — the item under
    /// the pointer decides the entries (clock, each status
    /// item, Control Hub), empty bar gets the general menu.
    fn open_bar_menu(&mut self, x: i32, root_x: i32, root_y: i32) {
        let items = if x >= self.clock_rect.0 && x < self.clock_rect.0 + self.clock_rect.1 {
            vec![markhor_appkit::MenuItem::new("Clock Settings…", "page:panel-items")]
        } else if let Some((_, _, kind)) = self.status_rects.iter().find(|(rx, w, _)| x >= *rx && x < rx + w) {
            match kind.as_str() {
                "wifi" => vec![markhor_appkit::MenuItem::new("Wi-Fi Settings\u{2026}", "page:wifi")],
                "bluetooth" => vec![markhor_appkit::MenuItem::new("Bluetooth Settings\u{2026}", "page:bluetooth")],
                "sound" => vec![markhor_appkit::MenuItem::new("Sound Settings\u{2026}", "page:sound")],
                _ => vec![markhor_appkit::MenuItem::new("Battery Settings…", "page:battery")],
            }
        } else if self.cc_rect.1 > 0 && x >= self.cc_rect.0 && x < self.cc_rect.0 + self.cc_rect.1 {
            vec![markhor_appkit::MenuItem::new("Menu Bar Settings…", "page:panel-items")]
        } else {
            vec![
                markhor_appkit::MenuItem::new("Menu Bar Settings…", "page:panel-items"),
                markhor_appkit::MenuItem::new("Desktop & Dock Settings…", "page:desktop-dock"),
            ]
        };
        self.ctx.open(&self.conn, root_x - 12, root_y + 6, items);
        println!("PANEL_MENU_OPEN x={}", x);
    }

    fn bar_menu_action(&mut self, action: &str) {
        if let Some(page) = action.strip_prefix("page:") {
            markhor_core::apps::launch(&["markhor-settings".into(), "--page".into(), page.to_string()]);
            println!("PANEL_MENU_PAGE {}", page);
        }
    }

    fn close_dropdown(&mut self) {
        self.menu_entrance = None;
        self.drag_slider = None;
        self.menu_sb_drag = None;
        if self.grabbed {
            self.grabbed = false;
            markhor_x11::ungrab_popup_pointer(&self.conn);
        }
        let was_open = self.menu_win.is_some();
        if let Some(w) = self.menu_win.take() {
            let _ = self.conn.destroy_window(w);
        }
        if was_open {
            if let Some(f) = self.prev_focus.take() {
                let _ = self.conn.set_input_focus(InputFocus::PARENT, f, Time::CURRENT_TIME);
            }
        }
        self.open_menu = None;
        self.dropdown = None;
        self.dropdown_kind = None;
        if was_open {
            self.draw_bar();
        }
        let _ = self.conn.flush();
    }

    /// CARD size of a menu (the window adds the popup margin on
    /// top of this — see open_dropdown). Height is item K2:
    /// menu_padding_y at BOTH ends, so the first and last items
    /// sit the same distance from the card edges.
    /// (card_w, card_h, content_h, view_h, max_scroll).
    /// v0.0.173: the card is capped to the screen below the
    /// bar (shared appkit menu_view); overflow scrolls
    /// instead of running off-screen (Contacts Group/Card
    /// menus at many groups).
    fn dropdown_geom_for(&self, menu: &Menu) -> Option<(i32, i32, i32, i32, i32)> {
        // Owner #14: cached by items+theme+screen; measuring
        // every label with pango on each show/draw/hover was
        // part of the menu-open cost.
        let (sw0, sh0) = markhor_x11::screen_size(&self.conn, self.screen);
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            self.theme.generation.hash(&mut h);
            sw0.hash(&mut h);
            sh0.hash(&mut h);
            for item in &menu.items {
                item.label.hash(&mut h);
                item.action.hash(&mut h);
            }
            h.finish()
        };
        if let Some((k, geom)) = *self.menu_geom_cache.borrow() {
            if k == key {
                return Some(geom);
            }
        }
        let m = &self.theme.metrics;
        let mut w = m.menu_min_width;
        let surf = markhor_render::new_surface(4, 4);
        let ctx = cairo::Context::new(&surf).unwrap();
        for item in &menu.items {
            if item.label != "-" {
                let (tw, _) = markhor_render::text_size(&ctx, &m.font_family, m.menu_font_size, markhor_render::Weight::Normal, &item.label);
                // R208: shared menu row geometry
                // (text_x + right inset + bubble inset).
                w = w.max(tw as i32
                    + markhor_appkit::menu_label_extra_w(m, false).ceil() as i32);
            }
            if parse_slider_pct(&item.action).is_some() {
                // A usable slider track even when every label
                // is short (v0.0.213).
                w = w.max(m.menu_slider_min_width.max(1));
            }
        }
        let (sw, _) = markhor_x11::screen_size(&self.conn, self.screen);
        // R12: cap at the screen even when menu_min_width (token
        // sanitises to 2048) exceeds it — the old .max(min_width)
        // kept a wider-than-screen card with its right side
        // (slider end, checkmarks) off-screen.
        w = w.min((sw as i32 - 16).max(80));
        let content_h = menu.items.iter().map(|i| item_h(i, m)).sum::<i32>();
        let (_, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let avail = if self.pos().vertical() {
            sh as i32 - 2 * m.spacing_xs
        } else {
            sh as i32 - (self.thickness() + m.spacing_xs) - m.spacing_xs
        };
        let view = markhor_appkit::menu_view(content_h, avail, m.menu_padding_y);
        let geom = (w, view.card_h, content_h, view.view_h, view.max_scroll);
        *self.menu_geom_cache.borrow_mut() = Some((key, geom));
        Some(geom)
    }

    fn dropdown_geom(&self) -> Option<(i32, i32, i32, i32, i32)> {
        let menu = self.dropdown.as_ref()?;
        self.dropdown_geom_for(menu)
    }

    fn item_at(&self, y: i32) -> i32 {
        let Some(menu) = self.dropdown.as_ref() else { return -1 };
        let Some((_, _, _, view_h, _)) = self.dropdown_geom() else { return -1 };
        let m = &self.theme.metrics;
        // Event coords are window coords; the card starts at
        // the popup margin. Shared scroll-aware hit-test.
        let heights: Vec<i32> = menu.items.iter().map(|i| item_h(i, m)).collect();
        let sep: Vec<bool> = menu.items.iter().map(|i| i.label == "-").collect();
        markhor_appkit::menu_item_at(&heights, &sep, m.menu_padding_y, view_h, self.menu_scroll, y - self.menu_mg)
    }

    /// v0.0.224 dropdown scrollbar press (window
    /// coords): thumb drags, track pages/jumps per
    /// scrollbar_click, only while shown per
    /// scrollbar_visibility; never activates/dismisses.
    fn menu_scrollbar_press(&mut self, win_x: i32, win_y: i32) -> bool {
        let m = self.theme.metrics.clone();
        if !markhor_appkit::scrollbar_shown(
            &m.scrollbar_visibility,
            self.menu_sb_drag.is_some(),
            self.menu_last_scroll.elapsed().as_millis()) {
            return false;
        }
        let Some((w, _h, _ch, view_h, max_scroll)) = self.dropdown_geom() else {
            return false;
        };
        if max_scroll <= 0 {
            return false;
        }
        let track_x = self.menu_mg + w - 10;
        let track_y = self.menu_mg + m.menu_padding_y;
        let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
            m.menu_padding_y, view_h, view_h, max_scroll, self.menu_scroll);
        let thumb_y = self.menu_mg + thumb_y;
        if win_x < track_x - m.spacing_xs
            || win_x >= track_x + 6 + m.spacing_xs
            || win_y < track_y || win_y >= track_y + view_h {
            return false;
        }
        self.menu_last_scroll = std::time::Instant::now();
        if win_y >= thumb_y && win_y < thumb_y + thumb_h {
            self.menu_sb_drag = Some((
                win_y - thumb_y, track_y, view_h, thumb_h, max_scroll));
            println!("PANEL_MENU_SB_DRAG_BEGIN scroll={} max_scroll={} grab={} thumb_y={} thumb_h={} track_x={} track_y={} track_h={}",
                self.menu_scroll, max_scroll, win_y - thumb_y,
                thumb_y, thumb_h, track_x, track_y, view_h);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                win_y, track_y, view_h, self.menu_scroll, max_scroll,
                view_h, m.scrollbar_click == "position");
            let delta = next - self.menu_scroll;
            self.scroll_dropdown(delta, None);
            println!("PANEL_MENU_SB_TRACK scroll={} max_scroll={}",
                self.menu_scroll, max_scroll);
        }
        true
    }

    /// Scroll the open dropdown by `delta` px (clamped,
    /// v0.0.173); re-hovers the row under window-y `win_y`
    /// when given. Logs PANEL_MENU_SCROLL on change.
    fn scroll_dropdown(&mut self, delta: i32, win_y: Option<i32>) {
        let Some((_, _, _, _, max_scroll)) = self.dropdown_geom() else { return };
        let new = (self.menu_scroll + delta).clamp(0, max_scroll);
        if new == self.menu_scroll {
            return;
        }
        self.menu_scroll = new;
        self.menu_last_scroll = std::time::Instant::now();
        if let Some(wy) = win_y {
            self.menu_hover = self.item_at(wy);
        }
        println!("PANEL_MENU_SCROLL scroll={} max_scroll={} hover={}", new, max_scroll, self.menu_hover);
        self.draw_dropdown();
    }

    /// Reveal the hovered row after a keyboard move.
    fn reveal_menu_hover(&mut self) {
        let Some(menu) = self.dropdown.clone() else { return };
        let Some((_, _, _, view_h, max_scroll)) = self.dropdown_geom() else { return };
        let m = self.theme.metrics.clone();
        let hover = self.menu_hover;
        if hover < 0 {
            return;
        }
        let top: i32 = menu.items.iter().take(hover as usize)
            .map(|i| item_h(i, &m)).sum();
        let ih = item_h(&menu.items[hover as usize], &m);
        let target = markhor_appkit::menu_reveal(self.menu_scroll, view_h, top, ih, max_scroll);
        let delta = target - self.menu_scroll;
        if delta != 0 {
            self.scroll_dropdown(delta, None);
        } else {
            self.draw_dropdown();
        }
    }

    /// Retained-mode dropdown (v0.0.39): backdrop/shadow node
    /// + card node + one node per item. Entrance frames
    /// present via changed-block diff; settled hover repaints
    /// and presents only the two affected item rows. Named
    /// deltas vs the old group paint (same as Control Hub
    /// v0.0.38): shadow full-strength from the first entrance
    /// frame, settle offset rounded to whole pixels, item
    /// text grayscale AA on its transparent retained raster.
    fn draw_dropdown(&mut self) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let Some(win) = self.menu_win else { return };
        let Some(menu) = self.dropdown.clone() else { return };
        let Some((w, h, _content_h, view_h, max_scroll)) = self.dropdown_geom() else { return };
        let scroll = self.menu_scroll;
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let mg = self.menu_mg;
        // v0.1.4 stage 2: comp-off the opaque menu window
        // drops into place; comp-on fades in the margin.
        let (alpha, dy) = match &self.menu_entrance {
            Some(e) if m.fade_on() => {
                e.note_frame();
                if mg > 0 { (e.alpha(), -e.offset(&m)) } else {
                    markhor_appkit::slide_window(&self.conn, win,
                        self.menu_rect.0,
                        self.menu_rect.1 - e.offset(&m).round() as i32);
                    (1.0, 0.0)
                }
            }
            _ => (1.0, 0.0),
        };
        if mg == 0 {
            markhor_render::shape_window_rounded(&self.conn, win, 0, 0, w, h, m.menu_radius);
        }
        let dy_i = dy.round() as i32;
        let common = {
            let mut v = VersionBuilder::new();
            v.u64(self.theme.generation)
                .str(&t.mode)
                .i32(mg).i32(w).i32(h)
                .i32(self.menu_rect.0).i32(self.menu_rect.1).i32(scroll).i32(max_scroll);
            v.finish()
        };
        let mut specs: Vec<NodeSpec> = vec![
            NodeSpec::new(1, Bounds::new(0, 0, w + 2 * mg, h + 2 * mg), common),
            NodeSpec::new(2, Bounds::new(mg, mg + dy_i, w, h), common).with_opacity(alpha),
        ];
        // v0.0.173: rows shifted by the scroll offset and
        // clipped to the viewport inside the padding; short
        // menus keep exactly the old bounds.
        let mut item_y: Vec<i32> = Vec::new();
        let mut item_clip: Vec<i32> = Vec::new();
        let mut y = m.menu_padding_y - scroll;
        for (i, item) in menu.items.iter().enumerate() {
            let ih = item_h(item, &m);
            item_y.push(y);
            // v0.0.215: hover pill fills the row exactly
            // (was y-1, eating 1px of menu_padding_y: card
            // gap 4 top vs 6 bottom, ink pad 8/6).
            let by = y;
            let clip_top = by.max(m.menu_padding_y);
            let clip_bot = (y + ih).min(m.menu_padding_y + view_h);
            item_clip.push(clip_top);
            if clip_bot > clip_top {
                let version = {
                    let mut v = VersionBuilder::new();
                    v.u64(self.theme.generation)
                        .str(&t.mode)
                        .str(&item.label)
                        .bool(item.enabled)
                        .bool(self.menu_hover == i as i32)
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
        // Scroll thumb (shared geometry, 6 px right edge),
        // only when the menu overflows.
        let (thumb_y, thumb_h) = if max_scroll > 0 {
            markhor_appkit::scrollbar_thumb(m.menu_padding_y, view_h, view_h, max_scroll, scroll)
        } else {
            (m.menu_padding_y, 0)
        };
        let sb_shown = markhor_appkit::scrollbar_shown(
            &m.scrollbar_visibility,
            self.menu_sb_drag.is_some(),
            self.menu_last_scroll.elapsed().as_millis());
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
        let items = menu.items.clone();
        let hover = self.menu_hover;
        let conn = &self.conn;
        let (_screen, _root) = (self.screen, self.root);
        let (_rect_x, _rect_y) = (self.menu_rect.0, self.menu_rect.1);
        let painter = &mut |id, ctx: &cairo::Context, _nw, _nh| {
            match id {
                1 => {
                    if mg > 0 {
                        ctx.translate(mg as f64, mg as f64);
                        markhor_render::draw_shadow(ctx, &m, 0.0, 0.0, w as f64, h as f64, m.menu_radius);
                    }
                }
                3 => {
                    markhor_render::fill_rounded(ctx, 0.0, 0.0, markhor_appkit::SCROLLBAR_THUMB_W, thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0, t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
                }
                2 => {
                    // r100fix1: shared popup alpha (mac-like
                    // translucent comp-on, solid comp-off);
                    // was 0.97, which read as opaque.
                    markhor_appkit::draw_popup_card(ctx, 0.0, 0.0, w as f64,
                        h as f64, m.menu_radius, m.popup_card_alpha(mg == 0), &t);
                }
                _ => {
                    let i = (id - 100) as usize;
                    let Some(item) = items.get(i) else { return };
                    let iy = item_y[i];
                    // Node-local: (0,0) is the row's clipped
                    // top; paint in card coords.
                    if item.label == "-" {
                        ctx.translate(0.0, -(item_clip[i] as f64));
                        markhor_appkit::draw_hairline_h(ctx,
                            m.menu_padding_x as f64,
                            iy as f64 + (m.menu_separator_height / 2) as f64,
                            (w - 2 * m.menu_padding_x.max(0)) as f64, &t);
                        return;
                    }
                    ctx.translate(0.0, -(item_clip[i] as f64));
                    let mut fo = cairo::FontOptions::new().unwrap();
                    fo.set_antialias(cairo::Antialias::Gray);
                    ctx.set_font_options(&fo);
                    let ih = item_h(item, &m);
                    // 2026-12-21: filled pair — hardcoded white
                    // on the raw dark blue measured 3.65:1 (and
                    // vanished on a yellow accent).
                    let (hot_fill, hot_ink) = t.colors.accent_pair();
                    // R208: shared menu row layout (bubble
                    // inset/height + bounded label, as
                    // context menus).
                    let row = markhor_appkit::menu_row_layout(&m, w as f64, iy as f64, ih as f64, false);
                    if hover == i as i32 && item.enabled {
                        markhor_render::draw_selection_bubble(ctx, row.bubble_x, row.bubble_y, row.bubble_w, row.bubble_h, m.selection_radius, hot_fill);
                    }
                    let col = if !item.enabled {
                        t.colors.c(&t.colors.text).with_alpha(m.disabled_alpha)
                    } else if hover == i as i32 {
                        hot_ink
                    } else {
                        t.colors.c(&t.colors.text)
                    };
                    if let Some(pct) = parse_slider_pct(&item.action) {
                        // v0.0.213 volume slider row: label
                        // above a full-width track (14px inset
                        // both ends, matching the text inset).
                        markhor_render::draw_text_vcenter(ctx, m.menu_padding_x as f64, iy as f64, m.menu_item_height as f64, &m.font_family, m.menu_font_size, markhor_render::Weight::Normal, col, &item.label);
                        let (track_x, track_w) = slider_track(w, &m);
                        let track_y = iy + m.menu_item_height + m.spacing_sm;
                        markhor_render::fill_rounded(ctx, track_x as f64, track_y as f64, track_w as f64, markhor_appkit::SLIDER_TRACK_H, markhor_appkit::SLIDER_TRACK_H / 2.0, col.with_alpha(0.35));
                        let knob_x = slider_knob_x(pct, track_x, track_w);
                        if knob_x > track_x {
                            // On the highlight the slider fill is
                            // the pair ink (white was invisible
                            // on yellow; a disabled hovered row
                            // has no bubble, so it keeps accent).
                            let fill = if hover == i as i32 && item.enabled {
                                hot_ink
                            } else {
                                t.colors.c(&t.colors.accent)
                            };
                            markhor_render::fill_rounded(ctx, track_x as f64, track_y as f64, (knob_x - track_x) as f64, markhor_appkit::SLIDER_TRACK_H, markhor_appkit::SLIDER_TRACK_H / 2.0, fill);
                        }
                        markhor_appkit::draw_slider_knob(ctx, knob_x as f64,
                            (track_y + 3) as f64,
                            markhor_appkit::ControlState::default(), &m, &t);
                    } else {
                        markhor_render::draw_text_box_vcenter(ctx, row.text_x, row.bubble_y, row.text_max_w, row.bubble_h, &m.font_family, m.menu_font_size, markhor_render::Weight::Normal, col, &item.label, false);
                    }
                }
            }
        };
        if alpha < 0.999 || self.menu_prev_alpha < 0.999 {
            self.menu_scene.frame_present_changed(conn, win, w + 2 * mg, h + 2 * mg, &specs, painter, m.repaint_block_px);
        } else {
            self.menu_scene.frame(conn, win, w + 2 * mg, h + 2 * mg, &specs, painter);
        }
        self.menu_prev_alpha = alpha;
    }

    /// Run a slow backend action (connect/pair/toggle)
    /// off-thread; the result lands via poll_pending.
    fn run_async<F>(&mut self, tag: &str, detail: &str, f: F)
    where
        F: FnOnce() -> Result<String, String> + Send + 'static,
    {
        if self.pending.is_some() {
            panel_log(tag, &format!("{} ignored-busy", detail));
            return;
        }
        panel_log(tag, &format!("{} start", detail));
        let (tx, rx) = std::sync::mpsc::channel();
        let tag_owned = tag.to_string();
        std::thread::spawn(move || {
            let res = f();
            let _ = tx.send((tag_owned, res));
        });
        self.pending = Some((rx, std::time::Instant::now(), tag.to_string()));
    }

    fn poll_pending(&mut self) {
        let Some((rx, started, tag)) = &self.pending else { return };
        if pending_expired(tag, started.elapsed().as_millis() as u64) {
            let tag = tag.clone();
            self.pending = None;
            panel_log(&tag, "timeout: backend did not answer, UI freed");
            self.invalidate_hw_caches();
            self.draw_bar();
            self.refresh_dropdown();
            return;
        }
        match rx.try_recv() {
            Ok((tag, res)) => {
                self.pending = None;
                match res {
                    Ok(msg) => panel_log(&tag, &format!("ok {}", msg)),
                    Err(e) => {
                        panel_log(&tag, &format!("error {}", e));
                        if tag == "wifi-connect" {
                            // A secured network with no saved
                            // profile needs a password: hand
                            // over to Control Hub, which has
                            // the password prompt (v0.0.213).
                            panel_log("wifi-connect", "open-control-center for password");
                            if markhor_ipc::call("control", &serde_json::json!({"cmd": "toggle"})).is_err() {
                                markhor_core::apps::launch(&["markhor-control".into(), "gui".into()]);
                            }
                            self.close_dropdown();
                        }
                    }
                }
                // Batch B: revalidate caches async; stale
                // menu/bar stay up until fresh data lands.
                self.invalidate_hw_caches();
                self.draw_bar();
                self.refresh_dropdown();
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.pending = None;
            }
        }
    }

    /// Apply a volume position (Batch B): optimistic mirror
    /// on the slider row + cached value, backend apply
    /// coalesced latest-wins on the applier worker with a
    /// timed pactl. The UI thread never forks here; errors
    /// land via poll_caches and trigger a cache revalidate.
    fn apply_volume(&mut self, pct: i32, commit: bool) {
        let pct = pct.clamp(0, 100);
        if commit {
            panel_log("sound-volume", &format!("pct={} commit", pct));
        }
        self.slider_applier.submit("volume", pct);
        let muted = self.sound_cache.get().map(|(_, m, _, _)| *m).unwrap_or(false);
        if let Some((_, muted, sinks, mic)) = self.sound_cache.get().cloned() {
            self.sound_cache.set((Some(pct), muted, sinks, mic));
        }
        // Bar icon follows the drag NOW (was: stale glyph
        // until the minute tick — owner item 5).
        mirror_sound_status(&mut self.status_items, Some(pct), muted);
        self.draw_bar();
        if let Some(menu) = &mut self.dropdown {
            for item in menu.items.iter_mut() {
                if parse_slider_pct(&item.action).is_some() {
                    item.action = format!("slider:sound:{}", pct);
                    item.label = format!("Volume {}%", pct);
                }
            }
        }
    }

    /// Activate one dropdown item: stay-open actions
    /// dispatch and refresh the menu in place; everything
    /// else dismisses first, like a normal menu.
    fn activate_item(&mut self, item: &Item) {
        if !item.enabled || item.label == "-" || parse_slider_pct(&item.action).is_some() {
            return;
        }
        if stay_open_action(&item.action) {
            self.dispatch(&item.action);
            self.draw_bar();
            self.refresh_dropdown();
        } else {
            let action = item.action.clone();
            self.close_dropdown();
            self.dispatch(&action);
        }
    }

    /// S5-017/018: open menu `idx` from keyboard/hover
    /// tracking, selecting its first actionable item when
    /// `select` (keyboard), like macOS.
    fn switch_to_menu(&mut self, idx: usize, select: bool, why: &str) {
        self.open_dropdown(idx);
        if select {
            if let Some(menu) = &self.dropdown {
                self.menu_hover = menu.items.iter()
                    .position(|i| i.enabled && i.label != "-")
                    .map(|i| i as i32).unwrap_or(-1);
            }
            self.draw_dropdown();
        }
        println!("PANEL_MENU_SWITCH idx={} why={} hover={}", idx, why, self.menu_hover);
    }

    /// R10: status kinds in visual (left-to-right) order.
    /// status_rects is built right-to-left, so reverse it.
    fn status_kinds_visual(&self) -> Vec<String> {
        let mut v: Vec<String> = self.status_rects.iter().map(|(_, _, k)| k.clone()).filter(|k| is_status_menu_kind(k)).collect();
        v.reverse();
        v.dedup();
        v
    }

    /// R10: one keyboard walk across app menus AND status
    /// menus (Wi-Fi/Bluetooth/Sound/Battery were pointer-only
    /// from focus-menubar). Position = app index, or
    /// menus.len() + status index. Wraps both ways.
    fn walk_menus(&mut self, delta: i32) {
        let kinds = self.status_kinds_visual();
        let total = self.menus.len() + kinds.len();
        if total == 0 { return; }
        let cur = if let Some(i) = self.open_menu {
            i as i32
        } else if let Some(kind) = &self.dropdown_kind {
            match kinds.iter().position(|k| k == kind) {
                Some(si) => (self.menus.len() + si) as i32,
                None => return,
            }
        } else { return };
        let next = neighbour_menu(cur.max(0) as usize, total, delta);
        if next < self.menus.len() {
            self.switch_to_menu(next, true, "key");
        } else {
            let kind = kinds[next - self.menus.len()].clone();
            self.open_status_menu(&kind);
            if let Some(menu) = &self.dropdown {
                self.menu_hover = menu.items.iter()
                    .position(|i| i.enabled && i.label != "-")
                    .map(|i| i as i32).unwrap_or(-1);
            }
            self.draw_dropdown();
            println!("PANEL_MENU_SWITCH status={} hover={}", kind, self.menu_hover);
        }
    }

    /// S5-005: Log Out… confirms first. The ellipsis item used
    /// to end the session instantly ("terminating 14 session
    /// app(s)"), unsaved work and all. A centred modal alert
    /// (shared appkit sheet), Cancel/Esc writes nothing, only
    /// the Log Out button (or Enter) calls the session.
    fn open_logout_confirm(&mut self) {
        if self.confirm.is_some() {
            return;
        }
        let m = self.theme.metrics.clone();
        // r300fix: centre on the primary monitor, truly
        // centred (was upper-third of the whole X screen).
        let mon = markhor_x11::primary_monitor(&self.conn, self.screen);
        // 2026-12-21 owner screenshot (dark, RDP/comp-off): a
        // thick opaque grey slab around the card. This window
        // was sized card+32 with a NON-standalone sheet, so
        // the sheet scrimmed the whole window with
        // colors.text at 0.32 — near-white in dark mode — and
        // comp-off nothing blends, so the 16 px margin was a
        // solid grey frame. A dialog in its own window IS the
        // card (the S12-007 portal rule): standalone sheet,
        // window exactly preferred_size, no scrim, no margin,
        // no shadow on either path — the Alt+Tab switcher's
        // clean shaped card, with the 1 px border stroked by
        // this host in draw_confirm (sheet_card must not, or
        // WM-framed portal sheets would double-border).
        let mut sheet = markhor_appkit::sheets::AlertSheet::confirm(
            "Are you sure you want to log out?",
            "All applications will quit. Unsaved changes may be lost.",
            "Log Out", false);
        sheet.standalone = true;
        let (pw, ph) = {
            let surf = markhor_render::new_surface(4, 4);
            let ctx = cairo::Context::new(&surf).unwrap();
            sheet.preferred_size(&ctx, &m)
        };
        let (x, y, w, h) = markhor_x11::centered_rect(mon, pw, ph);
        let Ok(win) = markhor_x11::create_argb_window_bg(
            &self.conn, self.screen, self.root, x as i16, y as i16,
            w as u16, h as u16, self.visual, self.colormap,
            EventMask::BUTTON_PRESS | EventMask::EXPOSURE | EventMask::KEY_PRESS,
            true, 0xff00_0000 | self.theme.theme.colors.surface_pixel(),
        ) else { return };
        markhor_x11::set_str_property(&self.conn, win, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), "markhor-logout-confirm");
        self.confirm = Some((win, sheet, w, h));
        self.prev_focus = self.conn.get_input_focus().ok()
            .and_then(|c| c.reply().ok()).map(|r| r.focus)
            .filter(|f| *f != 0 && *f != self.root);
        let _ = self.conn.map_window(win);
        let _ = self.conn.configure_window(win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
        let _ = self.conn.set_input_focus(InputFocus::PARENT, win, Time::CURRENT_TIME);
        markhor_x11::grab_popup_pointer(&self.conn, win);
        if self.keymap.is_none() {
            self.keymap = markhor_appkit::Keymap::load(&self.conn);
        }
        self.draw_confirm();
        println!("PANEL_LOGOUT_CONFIRM shown {}x{}+{}+{}", w, h, x, y);
        markhor_core::log("markhor-panel", "PANEL_LOGOUT_CONFIRM shown");
    }

    fn draw_confirm(&mut self) {
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let Some((win, sheet, w, h)) = &mut self.confirm else { return };
        let (win, w, h) = (*win, *w, *h);
        let mut surf = markhor_render::new_surface(w, h);
        {
            let ctx = cairo::Context::new(&surf).unwrap();
            // The standalone sheet fills the full rect; clip
            // it to the card radius so the corners are
            // transparent comp-on too (the X shape below is
            // what makes them real wallpaper comp-off), then
            // the host strokes the 1 px card border the
            // shadow would otherwise carry.
            markhor_render::rounded_rect(&ctx, 0.0, 0.0,
                w as f64, h as f64, m.card_radius);
            ctx.clip();
            markhor_appkit::sheets::set_standalone_comp_off(
                markhor_x11::comp_off(&self.conn, self.root));
            sheet.paint(&ctx, w, h, &m, &t);
            markhor_render::stroke_rounded(&ctx, 0.0, 0.0,
                w as f64, h as f64, m.card_radius,
                t.colors.c(&t.colors.border), 1.0);
        }
        markhor_render::shape_window_rounded(&self.conn, win, 0, 0, w, h, m.card_radius);
        markhor_render::present(&self.conn, win, &mut surf, 0, 0);
        let _ = self.conn.flush();
    }

    fn close_confirm(&mut self, logout: bool) {
        if let Some((win, _, _, _)) = self.confirm.take() {
            markhor_x11::ungrab_popup_pointer(&self.conn);
            let _ = self.conn.destroy_window(win);
            if let Some(f) = self.prev_focus.take() {
                let _ = self.conn.set_input_focus(InputFocus::PARENT, f, Time::CURRENT_TIME);
            }
            let _ = self.conn.flush();
        }
        if logout {
            println!("PANEL_LOGOUT_CONFIRMED");
            markhor_core::log("markhor-panel", "PANEL_LOGOUT_CONFIRMED");
            // confirmed:true — this dialog WAS the
            // confirmation. Without it the session treated
            // the call as unconfirmed and raised the WM's
            // own confirm-logout dialog as a second prompt
            // (found in the 2026-12-21 grey-slab audit).
            let _ = markhor_ipc::call("session", &serde_json::json!({"cmd": "logout", "confirmed": true}));
        } else {
            println!("PANEL_LOGOUT_CANCELLED");
        }
    }

    fn dispatch(&mut self, action: &str) {
        match action {
            _ if action.starts_with("minder:") => {
                let place = &action["minder:".len()..];
                let home = std::env::var("HOME").unwrap_or_default();
                let path = if place == "home" { home } else { format!("{}/{}", home, place) };
                markhor_core::apps::launch(&["markhor-files".into(), path]);
            }
            "settings" => {
                markhor_core::apps::launch(&["markhor-settings".into()]);
            }
            "about" => {
                markhor_core::apps::launch(&["markhor-settings".into(), "--page".into(), "about".into()]);
            }
            "about-app" => {
                // Item N5: a REAL About dialog for the focused
                // app, built from its .desktop data (name,
                // comment, icon, owning-package version) by
                // markhor-settings --about-app. Falls back to the
                // Markhor About page when no entry resolves.
                if !self.active_desktop.is_empty() {
                    markhor_core::apps::launch(&["markhor-settings".into(), "--about-app".into(), self.active_desktop.clone()]);
                    println!("PANEL_ABOUT_APP id={}", self.active_desktop);
                } else {
                    markhor_core::apps::launch(&["markhor-settings".into(), "--page".into(), "about".into()]);
                    println!("PANEL_ABOUT_APP fallback");
                }
            }
            "hide-app" => {
                let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "hide-app", "window": self.active_win}));
                println!("PANEL_HIDE_APP win={:#x}", self.active_win);
            }
            "hide-others" => {
                let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "hide-others", "window": self.active_win}));
                println!("PANEL_HIDE_OTHERS win={:#x}", self.active_win);
            }
            "show-all" => {
                let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "show-all", "window": self.active_win}));
                println!("PANEL_SHOW_ALL");
            }
            "darkmode" => {
                let cur = markhor_theme::Theme::load().mode;
                let next = if cur == "dark" { "light" } else { "dark" };
                let _ = markhor_theme::Theme::set_mode(next);
            }
            "lock" => {
                markhor_core::apps::launch(&["markhor-lock".into()]);
            }
            "logout" => self.open_logout_confirm(),
            "quit-app" => {
                // S5-010: WM_DELETE first, NEVER SIGTERM/pkill.
                // The old path SIGTERM'd the _NET_WM_PID (live:
                // unsaved Mousepad died with no save prompt).
                // Now every window of the app gets WM_DELETE via
                // the WM, so the app prompts/cancels/exits
                // itself. Desktop focused = Minder's windows by
                // class; none open = honest no-op, no pkill.
                let clients = markhor_x11::get_cardinals(&self.conn, self.root, self.atoms.net_client_list);
                let wins: Vec<Window> = if self.active_win != 0 {
                    let (inst, class) = markhor_x11::window_class(&self.conn, self.active_win);
                    let mut v: Vec<Window> = clients.into_iter().filter(|w| {
                        let (i2, c2) = markhor_x11::window_class(&self.conn, *w);
                        (!class.is_empty() && c2 == class) || (!inst.is_empty() && i2 == inst)
                    }).collect();
                    if !v.contains(&self.active_win) {
                        v.push(self.active_win);
                    }
                    v
                } else {
                    clients.into_iter().filter(|w| {
                        let (i2, c2) = markhor_x11::window_class(&self.conn, *w);
                        c2.eq_ignore_ascii_case("markhor-files") || i2.eq_ignore_ascii_case("markhor-files")
                    }).collect()
                };
                for w in &wins {
                    let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "close", "window": w}));
                }
                println!("PANEL_QUIT wm-delete windows={} app={}", wins.len(), self.active_name);
            }
            "win-close" => {
                let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "close", "window": self.active_win}));
            }
            "win-min" => {
                let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "minimise", "window": self.active_win}));
            }
            "win-zoom" => {
                let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "zoom", "window": self.active_win}));
            }
            "win-tile-left" => {
                let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "tile", "side": "left", "window": self.active_win}));
            }
            "win-tile-right" => {
                let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "tile", "side": "right", "window": self.active_win}));
            }
            "win-tile-top" => {
                let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "tile", "side": "top", "window": self.active_win}));
            }
            "win-tile-bottom" => {
                let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "tile", "side": "bottom", "window": self.active_win}));
            }
            _ if action.starts_with("win-move-space:") => {
                if let Ok(n) = action["win-move-space:".len()..].parse::<u32>() {
                    let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "space-move", "window": self.active_win, "index": n}));
                    println!("PANEL_MOVE_SPACE win={:#x} space={}", self.active_win, n + 1);
                }
            }
            _ if action.starts_with("pub:") => {
                // Item N5: forward the activation to the app
                // that published the menu, as a _MARKHOR_MENU_ACTION
                // ClientMessage carrying (menu, item) indices
                // into ITS published table.
                let parts: Vec<&str> = action.split(':').collect();
                if self.active_win != 0 && parts.len() == 3 {
                    if let (Ok(mi), Ok(ii)) = (parts[1].parse::<u32>(), parts[2].parse::<u32>()) {
                        if self.menu_action_atom == 0 {
                            self.menu_action_atom = self.conn
                                .intern_atom(false, b"_MARKHOR_MENU_ACTION")
                                .ok().and_then(|c| c.reply().ok())
                                .map(|r| r.atom).unwrap_or(0);
                        }
                        let atom = self.menu_action_atom;
                        if atom != 0 {
                            let ev = ClientMessageEvent {
                                response_type: x11rb::protocol::xproto::CLIENT_MESSAGE_EVENT,
                                format: 32,
                                sequence: 0,
                                window: self.active_win,
                                type_: atom,
                                data: ClientMessageData::from([mi, ii, 0, 0, 0]),
                            };
                            let _ = self.conn.send_event(false, self.active_win, EventMask::NO_EVENT, ev);
                            let _ = self.conn.flush();
                            println!("PANEL_MENU_ACTION app={} menu={} item={}", self.active_name, mi, ii);
                            markhor_core::log("markhor-panel", &format!("PANEL_MENU_ACTION app={} menu={} item={}", self.active_name, mi, ii));
                        }
                    }
                }
            }
            // ---- v0.0.213 status-menu actions ----
            "wifi-toggle" => {
                let on = !(self.wifi_nets.iter().any(|n| n.active) || !self.wifi_nets.is_empty());
                mirror_wifi_status(&mut self.status_items, on);
                self.run_async("wifi-toggle", &format!("on={}", on), move || {
                    markhor_core::wifi_set_enabled(on)
                });
            }
            "bt-toggle" => {
                // Cached powered state (Batch B: was a
                // synchronous bluetoothctl probe on click).
                let powered = self.bt_cache.get().and_then(|(_, p)| *p);
                let on = !powered.unwrap_or_else(|| {
                    self.bt_devs.iter().any(|d| d.connected) || !self.bt_devs.is_empty()
                });
                self.run_async("bt-toggle", &format!("on={}", on), move || {
                    markhor_core::bt_set_power(on)
                });
            }
            "sound-mute" => {
                let muted = self.sound_cache.get().map(|(_, m, _, _)| *m).unwrap_or(false);
                // Optimistic cache flip; worker applies timed.
                let vol = self.sound_cache.get().and_then(|(v, _, _, _)| *v);
                if let Some((vol, _, sinks, mic)) = self.sound_cache.get().cloned() {
                    self.sound_cache.set((vol, !muted, sinks, mic));
                }
                mirror_sound_status(&mut self.status_items, vol, !muted);
                self.run_async("sound-mute", &format!("muted={}", !muted), move || {
                    markhor_appkit::hw_async::sound_set_mute(!muted)
                });
            }
            "mic-mute" => {
                let mic_muted = self.sound_cache.get()
                    .and_then(|(_, _, _, mic)| mic.as_ref().map(|(m, _)| *m))
                    .unwrap_or(false);
                if let Some((vol, muted, sinks, mic)) =
                    self.sound_cache.get().cloned()
                {
                    let mic = mic.map(|(_, n)| (!mic_muted, n));
                    self.sound_cache.set((vol, muted, sinks, mic));
                }
                self.run_async("mic-mute",
                    &format!("muted={}", !mic_muted), move || {
                        markhor_core::sound_set_input_mute(!mic_muted)
                            .map(|_| if mic_muted {
                                "microphone unmuted".into()
                            } else { "microphone muted".into() })
                    });
            }
            _ if action.starts_with("wifi-net:") => {
                if let Ok(i) = action["wifi-net:".len()..].parse::<usize>() {
                    if let Some(net) = self.wifi_nets.get(i) {
                        let (ssid, active) = (net.ssid.clone(), net.active);
                        if active {
                            self.run_async("wifi-disconnect", &format!("ssid={}", ssid), || {
                                markhor_core::wifi_disconnect()
                            });
                        } else {
                            // Open network, or a saved profile:
                            // connect without a password. A
                            // secured unknown network fails and
                            // poll_pending opens Control Hub
                            // for the password prompt.
                            let target = ssid.clone();
                            self.run_async("wifi-connect", &format!("ssid={}", ssid), move || {
                                markhor_core::wifi_connect(&target, None)
                            });
                        }
                    }
                }
            }
            _ if action.starts_with("bt-dev:") => {
                if let Ok(i) = action["bt-dev:".len()..].parse::<usize>() {
                    if let Some(dev) = self.bt_devs.get(i) {
                        let (name, mac, connected, paired) =
                            (dev.name.clone(), dev.mac.clone(), dev.connected, dev.paired);
                        if connected {
                            let target = mac.clone();
                            self.run_async(
                                "bt-disconnect",
                                &format!("name={} mac={}", name, mac),
                                move || markhor_core::bt_disconnect(&target),
                            );
                        } else if paired {
                            let target = mac.clone();
                            self.run_async(
                                "bt-connect",
                                &format!("name={} mac={}", name, mac),
                                move || markhor_core::bt_connect(&target),
                            );
                        } else {
                            let target = mac.clone();
                            self.run_async(
                                "bt-pair",
                                &format!("name={} mac={}", name, mac),
                                move || match markhor_core::bt_pair(&target) {
                                    Ok(_) => markhor_core::bt_connect(&target).map_err(|e| {
                                        format!("Paired, but connecting failed: {}", e)
                                    }),
                                    Err(e) => Err(e),
                                },
                            );
                        }
                    }
                }
            }
            _ if action.starts_with("sink:") => {
                if let Ok(i) = action["sink:".len()..].parse::<usize>() {
                    if let Some((name, desc, _)) = self.sinks.get(i).cloned() {
                        self.run_async("sound-sink", &format!("desc={}", desc), move || {
                            markhor_appkit::hw_async::sound_set_sink(&name)
                        });
                    }
                }
            }
            _ if action.starts_with("page:") => {
                let page = &action["page:".len()..];
                markhor_core::apps::launch(&["markhor-settings".into(), "--page".into(), page.to_string()]);
                panel_log("settings-page", &format!("page={}", page));
            }
            _ => {}
        }
    }
}

fn main() {
    // v0.0.19 idle-PSS pass: return startup-transient heap pages
    // (icon/font decoding arenas) to the OS once settled, as
    // markhor-wm already does. One-shot; malloc_trim is thread-safe.
    markhor_render::spawn_heap_trim();
    let (conn, screen) = match markhor_x11::connect() {
        Ok(v) => v,
        Err(e) => {
            markhor_core::log("markhor-panel", &format!("connect failed: {}", e));
            std::process::exit(1);
        }
    };
    let root = markhor_x11::root(&conn, screen);
    let atoms = markhor_x11::Atoms::load(&conn).expect("atoms");
    let (visual, colormap) = markhor_x11::argb_visual(&conn, screen).expect("ARGB visual");
    let theme = LiveTheme::new();
    let (sw, sh) = markhor_x11::screen_size(&conn, screen);
    // Owner 2026-12-30: position from panel.toml (default top).
    let initial_items = load_panel_items();
    let thick = panel_thickness(&theme.metrics, initial_items.position);
    let mon = markhor_x11::primary_monitor(&conn, screen);
    let (bx, by, bw, bh) = panel_rect(initial_items.position, mon, thick);
    let win = markhor_x11::create_argb_window(
        &conn,
        screen,
        root,
        bx as i16,
        by as i16,
        bw.max(1) as u16,
        bh.max(1) as u16,
        visual,
        colormap,
        EventMask::BUTTON_PRESS | EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY,
        true,
    )
    .expect("panel window");
    // Dock type + strut so maximised windows and the WM workarea respect it.
    let _ = conn.change_property32(PropMode::REPLACE, win, atoms.net_wm_window_type, AtomEnum::ATOM, &[atoms.net_wm_window_type_dock]);
    let strut = panel_strut(initial_items.position, mon, sw as i32, sh as i32, thick);
    let _ = conn.change_property32(PropMode::REPLACE, win, atoms.net_wm_strut_partial, AtomEnum::CARDINAL, &strut);
    println!("PANEL_POSITION pos={} rect={},{},{}x{}", initial_items.position.name(), bx, by, bw, bh);
    markhor_x11::set_str_property(&conn, win, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), "markhor-panel");
    let _ = conn.map_window(win);
    let _ = conn.change_window_attributes(root, &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE));
    conn.flush().unwrap();

    let epoch_atom = markhor_x11::popup_epoch_atom(&conn);
    let ctx = markhor_appkit::context_menu(&conn, screen);
    let mut panel = Panel {
        conn,
        screen,
        root,
        atoms,
        win,
        visual,
        colormap,
        theme,
        menus: Vec::new(),
        open_menu: None,
        menu_win: None,
        menu_mg: 0,
        popup_epoch: 0,
        epoch_atom,
        menu_rect: (0, 0, 0, 0),
        grabbed: false,
        menu_hover: -1,
        menu_scroll: 0,
        menu_sb_drag: None,
        menu_last_scroll: std::time::Instant::now(),
        keymap: None,
        menu_entrance: None,
        active_win: 0,
        active_name: String::new(),
        published: Vec::new(),
        active_desktop: String::new(),
        clock: now_clock(&initial_items),
        status_items: Vec::new(),
        dropdown: None,
        dropdown_kind: None,
        wifi_nets: Vec::new(),
        bt_devs: Vec::new(),
        sinks: Vec::new(),
        pending: None,
        wifi_cache: markhor_appkit::hw_async::Swr::new(
            std::time::Duration::from_secs(10), std::time::Duration::from_secs(8)),
        bt_cache: markhor_appkit::hw_async::Swr::new(
            std::time::Duration::from_secs(10), std::time::Duration::from_secs(8)),
        sound_cache: markhor_appkit::hw_async::Swr::new(
            std::time::Duration::from_secs(5), std::time::Duration::from_secs(5)),
        // 2 s TTL + the loop's periodic refresh_status:
        // external volume/Wi-Fi changes (media keys,
        // Settings, Control Hub) reach the bar icons in
        // ~2 s, not at the next minute tick (item 5).
        status_cache: markhor_appkit::hw_async::Swr::new(
            std::time::Duration::from_secs(2), std::time::Duration::from_secs(8)),
        apps_cache: None,
        app_menu_atom: 0,
        menu_action_atom: 0,
        menus_key: String::new(),
        slider_applier: markhor_appkit::hw_async::LatestWins::new(
            std::time::Duration::from_millis(40),
            |key, pct| match key {
                "volume" => markhor_appkit::hw_async::sound_set_volume(pct),
                _ => Err(format!("unknown slider {}", key)),
            }),
        drag_slider: None,
        panel_mtime: panel_toml_mtime(),
        status_rects: Vec::new(),
        glyphs: markhor_render::GlyphCache::new(),
        icons: markhor_render::IconCache::new("WhiteSur"),
        sni_items: sni::start(),
        sni_sig: String::new(),
        items_cfg: initial_items,
        ctx,
        cc_rect: (0, 0),
        spot_rect: (0, 0),
        clock_rect: (0, 0),
        menus_limit: i32::MAX,
        scene: markhor_render::scene::Scene::new(),
        menu_scene: markhor_render::scene::Scene::new(),
        menu_prev_alpha: 1.0,
        confirm: None,
        type_buf: (String::new(), std::time::Instant::now()),
        desktops_cache: (1, 0),
        battery_cache: (-1, String::new()),
        menu_refresh_pending: false,
        apps_rx: None,
        menu_geom_cache: std::cell::RefCell::new(None),
        hidden: false,
        prev_focus: None,
    };
    // Owner #14: keymap snapshot at startup, not on first
    // menu open (measured 76 ms first click vs 4-5 ms after).
    panel.keymap = markhor_appkit::Keymap::load(&panel.conn);
    panel.prewarm_caches();
    panel.active_app_name();
    panel.refresh_status();
    panel.build_menus_cached();
    panel.draw_bar();
    println!("PANEL_READY height={}", panel.bar_h());
    markhor_core::log("markhor-panel", "PANEL_READY");

    // R5: panel IPC. Nobody served "panel" before, so the
    // WM's control-center shortcut called a dead socket and
    // the menu bar was unreachable keyboard-only. Commands:
    // focus-menubar (Ctrl+F2: open first menu, first item
    // selected), control-center (compat: toggle Control Hub).
    let focus_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let wake_pipe = markhor_x11::WakePipe::new();
    {
        let flag = focus_flag.clone();
        let waker = wake_pipe.as_ref().map(|p| p.waker());
        markhor_ipc::serve_background("panel", move |req| {
            match req.get("cmd").and_then(|c| c.as_str()) {
                Some("focus-menubar") => {
                    flag.store(true, std::sync::atomic::Ordering::SeqCst);
                    if let Some(w) = waker { w.wake(); }
                    serde_json::json!({"ok": true})
                }
                Some("control-center") => {
                    if markhor_ipc::call("control", &serde_json::json!({"cmd": "toggle"})).is_err() {
                        markhor_core::apps::launch(&["markhor-control".into(), "gui".into()]);
                    }
                    serde_json::json!({"ok": true})
                }
                _ => serde_json::json!({"ok": false}),
            }
        });
    }
    let mut last_minute = String::new();
    let mut last_status_poll = std::time::Instant::now();
    let (mut last_sw, mut last_sh) = markhor_x11::screen_size(&panel.conn, panel.screen);
    loop {
        if focus_flag.swap(false, std::sync::atomic::Ordering::SeqCst) {
            if let Some(p) = &wake_pipe { p.drain(); }
            // Reveal an autohidden bar, then open the first
            // menu keyboard-selected (Left/Right walk menus,
            // Up/Down/type-ahead/Enter/Esc already wired).
            if panel.hidden {
                panel.hidden = false;
                panel.apply_position_inner(false);
            }
            panel.build_menus_cached();
            if !panel.menus.is_empty() {
                panel.switch_to_menu(0, true, "focus-menubar");
            }
            println!("PANEL_FOCUS_MENUBAR hover={}", panel.menu_hover);
        }
        // v0.0.213: panel.toml config sync by mtime — a
        // Settings toggle applies within one loop pass
        // (~30ms), not at the next minute tick.
        let mtime = panel_toml_mtime();
        if mtime != panel.panel_mtime {
            panel.panel_mtime = mtime;
            let old_pos = panel.pos();
            let old_autohide = panel.items_cfg.autohide;
            panel.items_cfg = load_panel_items();
            panel.clock = now_clock(&panel.items_cfg);
            last_minute = panel.clock.clone();
            panel.refresh_status();
            if panel.pos() != old_pos {
                panel.apply_position();
            } else if panel.items_cfg.autohide != old_autohide {
                // Owner 2026-12-30: autohide applies live,
                // without closing an open menu.
                panel.apply_position_inner(false);
            } else {
                panel.draw_bar();
            }
            println!("PANEL_CONFIG_RELOAD");
            markhor_core::log("markhor-panel", "PANEL_CONFIG_RELOAD");
        }
        panel.poll_pending();
        // Live status icons: revalidate on the SWR TTL
        // cadence (worker thread; stale icons stay up).
        if last_status_poll.elapsed() >= std::time::Duration::from_secs(2) {
            last_status_poll = std::time::Instant::now();
            panel.refresh_status();
        }
        panel.poll_caches();
        panel.poll_apps();
        // Panel autohide tick: show when pointer is in the
        // bar / at its edge / a menu is open; hide otherwise.
        if panel.items_cfg.autohide {
            let show = panel.menu_win.is_some() || panel.confirm.is_some() || {
                match panel.conn.query_pointer(panel.root).ok()
                    .and_then(|c| c.reply().ok()) {
                    Some(r) => {
                        let (px, py) = (r.root_x as i32, r.root_y as i32);
                        let (sw, sh) = markhor_x11::screen_size(&panel.conn, panel.screen);
                        // While hidden only the 2px edge
                        // strip reveals (in_bar is the full
                        // bar rect, so hovering an app's
                        // titlebar revealed the bar too);
                        // while shown, staying in the bar
                        // keeps it shown.
                        (!panel.hidden && panel.in_bar(px, py)) || match panel.pos() {
                            PanelPos::Top => py <= 2,
                            PanelPos::Bottom => py >= sh as i32 - 3,
                            PanelPos::Left => px <= 2,
                            PanelPos::Right => px >= sw as i32 - 3,
                        }
                    }
                    None => true,
                }
            };
            if show == panel.hidden {
                panel.hidden = !show;
                panel.apply_position_inner(false);
                println!("PANEL_AUTOHIDE hidden={}", panel.hidden);
            }
        } else if panel.hidden {
            panel.hidden = false;
            panel.apply_position_inner(false);
        }
        panel.apply_pending_menu_refresh();
        if panel.ctx.is_open() {
            panel.ctx.tick(&panel.conn);
        }
        if panel.theme.poll() {
            panel.icons.set_theme(&panel.theme.theme.icon_theme.clone());
            panel.apply_position_inner(false);
            panel.build_menus_cached();
            panel.draw_bar();
            if panel.menu_win.is_some() {
                panel.draw_dropdown();
            }
        }
        // Live RANDR resize (v0.0.9 item A): the bar spans the full
        // width — resize our window, drop any open menu, redraw.
        {
            let (sw, sh) = markhor_x11::screen_size(&panel.conn, panel.screen);
            if sw != last_sw || sh != last_sh {
                last_sw = sw;
                last_sh = sh;
                panel.apply_position();
                panel.build_menus_cached();
                panel.draw_bar();
                println!("PANEL_RESIZED width={}", sw);
                markhor_core::log("markhor-panel", &format!("PANEL_RESIZED width={}", sw));
            }
        }
        let clock = now_clock(&panel.items_cfg);
        if clock != last_minute {
            last_minute = clock.clone();
            panel.clock = clock;
            panel.prewarm_caches();
            panel.active_app_name();
            panel.refresh_status();
            panel.build_menus_cached();
            panel.draw_bar();
        }
        // v0.0.19 entrance tick: redraw the dropdown each loop
        // pass while its entrance is unsettled.
        // R121: entrance tick pacing honours the reduced
        // profile comp-off (was frame_interval_ms(false):
        // full 60fps redraws of an opaque dropdown on the
        // RDP pipe, while the wait below already reduced).
        let menu_reduced = panel.theme.metrics.reduced_performance(
            markhor_x11::comp_off(&panel.conn, panel.root));
        let menu_animating = panel.menu_win.is_some()
            && panel.theme.metrics.animations_on()
            && panel.menu_entrance.as_ref().map(|e| e.active() && e.due(panel.theme.metrics.frame_interval_ms(menu_reduced))).unwrap_or(false);
        if menu_animating {
            panel.draw_dropdown();
        }
        let event = match panel.conn.poll_for_event() {
            Ok(Some(e)) => e,
            Ok(None) => {
                // Block on the X socket (perf 2026-12-23):
                // menu clicks wake instantly; idle timeout
                // 100 ms still lands clock/config changes
                // imperceptibly (was a 30 ms sleep loop).
                let wait = if menu_animating { panel.theme.metrics.frame_interval_ms(menu_reduced) } else { 100 };
                let extra: Vec<i32> = wake_pipe.as_ref().map(|p| vec![p.read_fd()]).unwrap_or_default();
                markhor_x11::wait_readable_fds(&panel.conn, &extra, wait);
                continue;
            }
            Err(_) => break,
        };
        // S5-005: the Log Out confirmation is modal.
        if panel.confirm.is_some() {
            use markhor_appkit::sheets::SheetOutcome;
            match &event {
                Event::Expose(e) if panel.confirm.as_ref().map(|c| c.0) == Some(e.window) => {
                    panel.draw_confirm();
                }
                Event::ButtonPress(e) if e.detail == 1 => {
                    let out = panel.confirm.as_mut().map(|c| c.1.press(e.event_x as i32, e.event_y as i32));
                    match out {
                        Some(SheetOutcome::Done(_)) => panel.close_confirm(true),
                        Some(SheetOutcome::Cancelled) => panel.close_confirm(false),
                        _ => {} // outside the buttons: stay (modal)
                    }
                }
                Event::KeyPress(e) => {
                    let key = match &panel.keymap {
                        Some(km) => km.decode(e.detail, u16::from(e.state)),
                        None => markhor_appkit::decode_key(e.detail, u16::from(e.state)),
                    };
                    if let Some(k) = key {
                        let out = panel.confirm.as_mut().map(|c| c.1.key(&k));
                        match out {
                            Some(SheetOutcome::Done(_)) => panel.close_confirm(true),
                            Some(SheetOutcome::Cancelled) => panel.close_confirm(false),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
            let _ = panel.conn.flush();
            continue;
        }
        // Item P7: an open bar context menu claims events first.
        if panel.ctx.is_open() {
            match panel.ctx.handle_event(&panel.conn, &event) {
                markhor_appkit::menu::Outcome::Action(a) => {
                    panel.bar_menu_action(&a);
                    let _ = panel.conn.flush();
                    continue;
                }
                markhor_appkit::menu::Outcome::Closed | markhor_appkit::menu::Outcome::Consumed => {
                    let _ = panel.conn.flush();
                    continue;
                }
                markhor_appkit::menu::Outcome::Ignored => {}
            }
        }
        match event {
            Event::Expose(e) => {
                if e.count > 0 { continue; } // coalesce shape-expose burst (v0.0.53)
                if e.window == panel.win {
                    // Expose: pixels lost, rasters valid.
                    panel.scene.invalidate_present();
                    panel.draw_bar();
                } else if Some(e.window) == panel.menu_win {
                    panel.menu_scene.invalidate_present();
                    panel.draw_dropdown();
                }
            }
            Event::PropertyNotify(e) => {
                if e.atom == panel.atoms.net_active_window {
                    panel.active_app_name();
                    panel.build_menus_cached();
                    panel.draw_bar();
                }
                if e.atom == panel.atoms.net_current_desktop
                    || e.atom == panel.atoms.net_number_of_desktops
                {
                    // Owner #14: keep the desktops cache live
                    // so menu open never fetches it.
                    panel.prewarm_caches();
                    panel.build_menus_cached();
                }
                // Item P8: another shell popup opened — close ours.
                if e.atom == panel.epoch_atom && panel.menu_win.is_some() {
                    if markhor_x11::popup_epoch(&panel.conn, panel.root) != panel.popup_epoch {
                        panel.close_dropdown();
                        println!("PANEL_MENU_EPOCH_CLOSE");
                    }
                }
            }
            Event::ButtonPress(e) => {
                if (e.detail == 4 || e.detail == 5) && panel.menu_win.is_some() {
                    // v0.0.173: wheel scrolls the open dropdown
                    // (before, a wheel press inside dispatched
                    // the hovered item like a click).
                    let (rx, ry) = (e.root_x as i32, e.root_y as i32);
                    let (mx, my, mw, mh) = panel.menu_rect;
                    if rx >= mx && rx < mx + mw && ry >= my && ry < my + mh {
                        let m = panel.theme.metrics.clone();
                        let delta = markhor_appkit::menu_wheel_delta(e.detail, m.menu_item_height, m.scroll_factor());
                        panel.scroll_dropdown(delta, Some(e.event_y as i32));
                    }
                } else if (e.detail == 4 || e.detail == 5) && e.event == panel.win {
                    // Wheel over the Sound item adjusts the
                    // volume (v0.0.213).
                    let x = panel.along(e.root_x as i32, e.root_y as i32);
                    if panel.status_rects.iter().any(|(rx, w, k)| k == "sound" && x >= *rx && x < rx + w) {
                        // Cached volume (Batch B: was a
                        // synchronous pactl fork per notch).
                        panel.sound_cache.refresh_if_stale(fetch_sound);
                        if let Some(vol) = panel.sound_cache.get().and_then(|(v, _, _, _)| *v) {
                            let pct = (vol + if e.detail == 4 { 5 } else { -5 }).clamp(0, 100);
                            panel.apply_volume(pct, true);
                            panel.draw_bar();
                        }
                    }
                } else if e.detail == 3 && e.event == panel.win {
                    // Indicator item: right-click is its
                    // ContextMenu (SNI spec), not the bar menu.
                    let x = panel.along(e.root_x as i32, e.root_y as i32);
                    let sni_kind = panel.status_rects.iter()
                        .find(|(rx, w, k)| k.starts_with("sni:")
                            && x >= *rx && x < rx + w)
                        .map(|(_, _, k)| k.clone());
                    if let Some((svc, path)) = sni_kind.as_deref()
                        .and_then(parse_sni_kind)
                    {
                        panel.close_dropdown();
                        if let Some(item) = panel.sni_items.lock().unwrap()
                            .iter().find(|i| i.service == svc && i.path == path).cloned()
                        {
                            sni::activate(&item,
                                e.root_x as i32, e.root_y as i32, true);
                        }
                    } else {
                        // Item P7: right-click opens the per-item
                        // context menu (clock / status items / bar).
                        panel.open_bar_menu(x, e.root_x as i32, e.root_y as i32);
                        println!("PANEL_RIGHTCLICK menu");
                    }
                } else if panel_primary_click(e.detail) && e.event == panel.win {
                    let x = panel.along(e.root_x as i32, e.root_y as i32);
                    if let Some(kind) = panel
                        .status_rects
                        .iter()
                        .find(|(rx, w, _)| x >= *rx && x < rx + w)
                        .map(|(_, _, k)| k.clone())
                    {
                        if let Some((svc, path)) = parse_sni_kind(&kind) {
                            // Indicator item: Activate it.
                            panel.close_dropdown();
                            if let Some(item) = panel.sni_items.lock().unwrap()
                                .iter().find(|i| i.service == svc && i.path == path).cloned()
                            {
                                sni::activate(&item,
                                    e.root_x as i32, e.root_y as i32, false);
                            }
                        } else if panel.dropdown_kind.as_deref() == Some(kind.as_str()) {
                            panel.close_dropdown();
                        } else {
                            panel.open_status_menu(&kind);
                        }
                    } else if let Some(idx) = panel.menus.iter().position(|mn| x >= mn.x - 4 && x < mn.x + mn.w && x < panel.menus_limit) {
                        // r100fix1: a menu left open without
                        // the grab (another popup held it)
                        // must not eat this click: same title
                        // toggles closed, another switches.
                        if panel.open_menu == Some(idx) {
                            panel.close_dropdown();
                        } else {
                            panel.open_dropdown(idx);
                        }
                    } else if x >= panel.cc_rect.0 && x < panel.cc_rect.0 + panel.cc_rect.1 {
                        // Toggle the running Control Hub; only
                        // launch when none is running. Launching
                        // unconditionally double-toggled (the new
                        // process's startup toggle hid the panel
                        // the IPC toggle had just shown), so CC
                        // never reopened after its first close
                        // (v0.0.38 proof find).
                        panel.close_dropdown();
                        if markhor_ipc::call("control", &serde_json::json!({"cmd": "toggle"})).is_err() {
                            markhor_core::apps::launch(&["markhor-control".into(), "gui".into()]);
                        }
                        panel_log("open-target", "control-center");
                    } else if x >= panel.spot_rect.0 && x < panel.spot_rect.0 + panel.spot_rect.1 {
                        panel.close_dropdown();
                        // r100fix1: IPC failure used to be
                        // swallowed — the item simply did
                        // not open. Launch the owner instead.
                        if markhor_ipc::call("launcher", &serde_json::json!({"cmd": "spotlight"})).is_err() {
                            markhor_core::apps::launch(&["markhor-launcher".into(), "spotlight".into()]);
                        }
                        panel_log("open-target", "spotlight");
                    } else if x >= panel.clock_rect.0 && x < panel.clock_rect.0 + panel.clock_rect.1 {
                        panel.close_dropdown();
                        if markhor_ipc::call("notify", &serde_json::json!({"cmd": "toggle-center"})).is_err() {
                            markhor_core::apps::launch(&["markhor-notify".into(), "center".into()]);
                        }
                        panel_log("open-target", "notice-center");
                    } else if panel.menu_win.is_some() {
                        panel.close_dropdown();
                    }
                } else if Some(e.event) == panel.menu_win {
                    // Item P8: with the pointer grab held, presses
                    // ANYWHERE arrive here — decide by root coords.
                    // Inside the window: the item logic below.
                    // On the bar over another title: switch menus
                    // (macOS). Anywhere else: dismiss, consumed.
                    let (rx, ry) = (e.root_x as i32, e.root_y as i32);
                    let (mx, my, mw, mh) = panel.menu_rect;
                    let inside = rx >= mx && rx < mx + mw && ry >= my && ry < my + mh;
                    if !inside {
                        if panel.in_bar(rx, ry) {
                            let along = panel.along(rx, ry);
                            if let Some(idx) = panel.menus.iter().position(|mn| along >= mn.x - 4 && along < mn.x + mn.w && along < panel.menus_limit) {
                                if panel.open_menu == Some(idx) {
                                    panel.close_dropdown();
                                } else {
                                    panel.open_dropdown(idx);
                                }
                            } else if let Some(kind) = panel
                                .status_rects
                                .iter()
                                .find(|(x0, w, _)| along >= *x0 && along < x0 + w)
                                .map(|(_, _, k)| k.clone())
                            {
                                if let Some(svc) = kind.strip_prefix("sni:") {
                                    panel.close_dropdown();
                                    if let Some(item) = panel.sni_items.lock().unwrap()
                                        .iter().find(|i| i.service == svc).cloned()
                                    {
                                        sni::activate(&item, rx, ry, false);
                                    }
                                } else if panel.dropdown_kind.as_deref() == Some(kind.as_str()) {
                                    panel.close_dropdown();
                                } else {
                                    panel.open_status_menu(&kind);
                                }
                            } else if along >= panel.cc_rect.0 && along < panel.cc_rect.0 + panel.cc_rect.1 {
                                panel.close_dropdown();
                                if markhor_ipc::call("control", &serde_json::json!({"cmd": "toggle"})).is_err() {
                                    markhor_core::apps::launch(&["markhor-control".into(), "gui".into()]);
                                }
                            } else if along >= panel.spot_rect.0 && along < panel.spot_rect.0 + panel.spot_rect.1 {
                                panel.close_dropdown();
                                if markhor_ipc::call("launcher", &serde_json::json!({"cmd": "spotlight"})).is_err() {
                                    markhor_core::apps::launch(&["markhor-launcher".into(), "spotlight".into()]);
                                }
                                panel_log("open-target", "spotlight");
                            } else if along >= panel.clock_rect.0 && along < panel.clock_rect.0 + panel.clock_rect.1 {
                                panel.close_dropdown();
                                if markhor_ipc::call("notify", &serde_json::json!({"cmd": "toggle-center"})).is_err() {
                                    markhor_core::apps::launch(&["markhor-notify".into(), "center".into()]);
                                }
                                panel_log("open-target", "notice-center");
                            } else {
                                panel.close_dropdown();
                            }
                        } else {
                            panel.close_dropdown();
                        }
                        let _ = panel.conn.flush();
                    }
                    if inside && e.detail == 1 && panel.menu_scrollbar_press(e.event_x as i32, e.event_y as i32) {
                        // v0.0.224: thumb/track consumed,
                        // menu stays open.
                    } else if inside && e.detail == 1 {
                        let idx = panel.item_at(e.event_y as i32);
                        if idx >= 0 {
                            let item = panel
                                .dropdown
                                .as_ref()
                                .and_then(|menu| menu.items.get(idx as usize))
                                .cloned();
                            if let Some(item) = item {
                                if parse_slider_pct(&item.action).is_some() {
                                    // Slider press: jump to the
                                    // pointer, start the drag,
                                    // keep the menu open.
                                    if let Some((w, _, _, _, _)) = panel.dropdown_geom() {
                                        let (track_x, track_w) = slider_track(w, &panel.theme.metrics);
                                        let pct = slider_pct_at(e.event_x as i32 - panel.menu_mg, track_x, track_w);
                                        panel.drag_slider = Some((pct, std::time::Instant::now()));
                                        panel.menu_hover = idx;
                                        panel.apply_volume(pct, false);
                                        panel.draw_dropdown();
                                    }
                                } else {
                                    panel.activate_item(&item);
                                }
                            }
                        } else {
                            panel.close_dropdown();
                        }
                    }
                }
            }
            Event::MotionNotify(e) => {
                if Some(e.event) == panel.menu_win {
                    if let Some((grab, track_y, track_h, thumb_h, max_scroll)) = panel.menu_sb_drag {
                        let next = markhor_appkit::scrollbar_drag_scroll(
                            e.event_y as i32, grab, track_y, track_h, thumb_h, max_scroll);
                        let delta = next - panel.menu_scroll;
                        if delta != 0 {
                            panel.scroll_dropdown(delta, None);
                            println!("PANEL_MENU_SB_DRAG scroll={} max_scroll={}",
                                panel.menu_scroll, max_scroll);
                        }
                    } else if let Some((last_pct, _last_apply)) = panel.drag_slider {
                        // Volume drag: mirror instantly, apply
                        // coalesced on the worker (Batch B).
                        if let Some((w, _, _, _, _)) = panel.dropdown_geom() {
                            let (track_x, track_w) = slider_track(w, &panel.theme.metrics);
                            let pct = slider_pct_at(e.event_x as i32 - panel.menu_mg, track_x, track_w);
                            if pct != last_pct {
                                panel.apply_volume(pct, false);
                                panel.drag_slider = Some((pct, std::time::Instant::now()));
                                panel.draw_dropdown();
                            }
                        }
                    } else if panel.in_bar(e.root_x as i32, e.root_y as i32) {
                        // S5-018 hover tracking: with a menu open,
                        // sliding along the bar switches menus
                        // (the grab delivers motion here with root
                        // coords). Same title = no-op, so no flicker.
                        let rx = panel.along(e.root_x as i32, e.root_y as i32);
                        if let Some(idx) = panel.menus.iter().position(|mn| rx >= mn.x - 4 && rx < mn.x + mn.w && rx < panel.menus_limit) {
                            if panel.open_menu != Some(idx) {
                                panel.switch_to_menu(idx, false, "hover");
                            }
                        } else if let Some(kind) = panel.status_rects.iter()
                            .find(|(x0, w, _)| rx >= *x0 && rx < x0 + w)
                            .map(|(_, _, k)| k.clone())
                        {
                            if panel.dropdown_kind.as_deref() != Some(kind.as_str()) {
                                panel.open_status_menu(&kind);
                                println!("PANEL_MENU_SWITCH status={} why=hover", kind);
                            }
                        }
                    } else {
                        let idx = panel.item_at(e.event_y as i32);
                        if idx != panel.menu_hover {
                            panel.menu_hover = idx;
                            panel.draw_dropdown();
                        }
                    }
                }
            }
            Event::ButtonRelease(e) => {
                if e.detail == 1 {
                    if let Some((_, _, _, _, max_scroll)) = panel.menu_sb_drag.take() {
                        panel.menu_last_scroll = std::time::Instant::now();
                        println!("PANEL_MENU_SB_DRAG_END scroll={} max_scroll={}",
                            panel.menu_scroll, max_scroll);
                        panel.draw_dropdown();
                    }
                    if let Some((pct, _)) = panel.drag_slider.take() {
                        panel.apply_volume(pct, true);
                        panel.draw_bar();
                    }
                }
            }
            Event::KeyPress(e) => {
                // v0.0.224: keysym decode (RDP layouts).
                let key = match &panel.keymap {
                    Some(km) => km.decode(e.detail, u16::from(e.state)),
                    None => markhor_appkit::decode_key(e.detail, u16::from(e.state)),
                };
                if key == Some(markhor_appkit::Key::Escape) {
                    panel.close_dropdown();
                } else if panel.menu_win.is_some() {
                    // v0.0.173: keyboard navigation for the
                    // dropdown (macOS): Up/Down step,
                    // PageUp/PageDown jump a viewport,
                    // Home/End jump to the ends, Return/space
                    // activates. The selection scrolls into
                    // view in a bounded menu.
                    match key {
                        Some(markhor_appkit::Key::Up | markhor_appkit::Key::Down | markhor_appkit::Key::PageUp | markhor_appkit::Key::PageDown | markhor_appkit::Key::Home | markhor_appkit::Key::End) => {
                            if let Some(menu) = panel.dropdown.clone() {
                                let actionable: Vec<bool> = menu.items.iter()
                                    .map(|i| i.label != "-" && i.enabled).collect();
                                let m = panel.theme.metrics.clone();
                                let view_h = panel.dropdown_geom().map(|g| g.3).unwrap_or(0);
                                let page = (view_h / m.menu_item_height.max(1)).max(2);
                                let delta = match key {
                                    Some(markhor_appkit::Key::Down) => 1,
                                    Some(markhor_appkit::Key::Up) => -1,
                                    Some(markhor_appkit::Key::PageDown) => page,
                                    Some(markhor_appkit::Key::PageUp) => -page,
                                    Some(markhor_appkit::Key::End) => actionable.len() as i32,
                                    _ => -(actionable.len() as i32),
                                };
                                let next = markhor_appkit::menu_step(&actionable, panel.menu_hover, delta);
                                if next >= 0 {
                                    panel.menu_hover = next;
                                    panel.reveal_menu_hover();
                                    println!("PANEL_MENU_KEY hover={} scroll={}", panel.menu_hover, panel.menu_scroll);
                                }
                            }
                        }
                        Some(markhor_appkit::Key::Enter) | Some(markhor_appkit::Key::Char(' ')) => {
                            let hover = panel.menu_hover;
                            if hover >= 0 {
                                let item = panel
                                    .dropdown
                                    .as_ref()
                                    .and_then(|menu| menu.items.get(hover as usize))
                                    .cloned();
                                if let Some(item) = item {
                                    panel.activate_item(&item);
                                }
                            }
                        }
                        Some(markhor_appkit::Key::Left) | Some(markhor_appkit::Key::Right) => {
                            // Left/Right adjust the volume when
                            // the slider row is selected.
                            let hover = panel.menu_hover;
                            let pct = panel
                                .dropdown
                                .as_ref()
                                .and_then(|menu| menu.items.get(hover.max(0) as usize))
                                .and_then(|item| parse_slider_pct(&item.action));
                            if let Some(pct) = pct {
                                let next = (pct + if key == Some(markhor_appkit::Key::Right) { 5 } else { -5 }).clamp(0, 100);
                                panel.apply_volume(next, true);
                                panel.draw_bar();
                                panel.refresh_dropdown();
                                println!("PANEL_MENU_KEY volume={}", next);
                            } else {
                                // S5-017 + R10: Left/Right walk
                                // app menus then status menus
                                // (wrapping), first actionable
                                // item selected.
                                let delta = if key == Some(markhor_appkit::Key::Right) { 1 } else { -1 };
                                panel.walk_menus(delta);
                            }
                        }
                        Some(markhor_appkit::Key::Tab) => {
                            // R10: Tab/Shift+Tab walk menus too —
                            // the escape from the Sound slider row,
                            // where Left/Right adjusts volume.
                            let shift = u16::from(e.state) & 1 != 0;
                            panel.walk_menus(if shift { -1 } else { 1 });
                        }
                        Some(markhor_appkit::Key::Char(c)) if c.is_alphanumeric() => {
                            // S5-017 type-ahead: keystrokes within
                            // 800 ms accumulate ("lo" -> Log Out);
                            // a fresh single letter cycles from the
                            // item after the current selection.
                            let fresh = panel.type_buf.1.elapsed() > std::time::Duration::from_millis(800);
                            if fresh {
                                panel.type_buf.0.clear();
                            }
                            panel.type_buf.0.push(c);
                            panel.type_buf.1 = std::time::Instant::now();
                            if let Some(menu) = panel.dropdown.clone() {
                                let from = if panel.type_buf.0.chars().count() == 1 {
                                    panel.menu_hover + 1
                                } else { 0 };
                                let idx = type_ahead(&menu.items, &panel.type_buf.0.clone(), from);
                                if idx >= 0 {
                                    panel.menu_hover = idx;
                                    panel.reveal_menu_hover();
                                    println!("PANEL_MENU_KEY typeahead={:?} hover={}", panel.type_buf.0, idx);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        let _ = panel.conn.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(items: &[Item]) -> Vec<(String, String, bool)> {
        items.iter().map(|i| (i.label.clone(), i.action.clone(), i.enabled)).collect()
    }

    #[test]
    fn audit_20261220_opacity_typeahead_neighbour() {
        // S5-029: comp-off 0.3 vs 1.0 must differ, clamped >=0.55.
        let surface = Rgba(1.0, 1.0, 1.0, 1.0);
        let dim = bar_colour(surface, 0.3, true, Some((0.0, 0.0, 0.0)));
        let full = bar_colour(surface, 1.0, true, Some((0.0, 0.0, 0.0)));
        assert!((dim.0 - 0.55).abs() < 1e-9 && full.0 == 1.0 && dim.3 == 1.0);
        assert_eq!(bar_colour(surface, 0.3, false, None).3, 0.3);
        // S14-024: panel_alpha Theme (0) resolves to the
        // theme's surface_alpha, and that alpha moves the
        // comp-off bar (0.72 blends, 1.0 is the surface).
        let mut m = markhor_theme::Metrics::default();
        assert_eq!(m.panel_alpha, 0.0);
        let theme_dim = bar_colour(surface, m.effective_panel_alpha(0.72), true, Some((0.0, 0.0, 0.0)));
        assert!((theme_dim.0 - 0.72).abs() < 1e-9, "{theme_dim:?}");
        let theme_full = bar_colour(surface, m.effective_panel_alpha(1.0), true, Some((0.0, 0.0, 0.0)));
        assert_eq!(theme_full.0, 1.0);
        // Reduce Transparency pins the bar opaque comp-off.
        m.reduce_transparency = true;
        assert_eq!(bar_colour(surface, m.effective_panel_alpha(0.3), true, Some((0.0, 0.0, 0.0))).0, 1.0);
        // S5-017
        let items = vec![
            Item { label: "About".into(), action: "a".into(), enabled: true },
            sep(),
            Item { label: "Lock Screen".into(), action: "l".into(), enabled: true },
            Item { label: "Log Out…".into(), action: "o".into(), enabled: true },
            Item { label: "Log Disabled".into(), action: "d".into(), enabled: false },
        ];
        assert_eq!(type_ahead(&items, "lo", 0), 2);
        assert_eq!(type_ahead(&items, "log ", 0), 3);
        assert_eq!(type_ahead(&items, "l", 3), 3);
        assert_eq!(type_ahead(&items, "z", 0), -1);
        assert_eq!(neighbour_menu(0, 4, -1), 3);
        assert_eq!(neighbour_menu(3, 4, 1), 0);
    }

    #[test]
    fn panel_position_geometry() {
        // Owner 2026-12-30: top default, bottom/left/right.
        assert_eq!(PanelPos::parse(None), PanelPos::Top);
        assert_eq!(PanelPos::parse(Some("bottom")), PanelPos::Bottom);
        assert_eq!(PanelPos::parse(Some(" Left ")), PanelPos::Left);
        assert_eq!(PanelPos::parse(Some("nonsense")), PanelPos::Top);
        let mon = markhor_x11::Monitor { x: 0, y: 0, w: 1280, h: 800, primary: true };
        assert_eq!(panel_rect(PanelPos::Top, mon, 25), (0, 0, 1280, 25));
        assert_eq!(panel_rect(PanelPos::Bottom, mon, 25), (0, 775, 1280, 25));
        assert_eq!(panel_rect(PanelPos::Left, mon, 44), (0, 0, 44, 800));
        assert_eq!(panel_rect(PanelPos::Right, mon, 44), (1236, 0, 44, 800));
        // Struts reserve exactly the bar edge.
        assert_eq!(&panel_strut(PanelPos::Top, mon, 1280, 800, 25)[0..4], &[0, 0, 25, 0]);
        assert_eq!(&panel_strut(PanelPos::Bottom, mon, 1280, 800, 25)[0..4], &[0, 0, 0, 25]);
        assert_eq!(&panel_strut(PanelPos::Left, mon, 1280, 800, 44)[0..4], &[44, 0, 0, 0]);
        assert_eq!(&panel_strut(PanelPos::Right, mon, 1280, 800, 44)[0..4], &[0, 44, 0, 0]);
        assert_eq!(panel_strut(PanelPos::Left, mon, 1280, 800, 44)[5], 799);
        // R28: primary is the second monitor in the screen:
        // bar + strut range follow it, not the whole screen.
        let mon2 = markhor_x11::Monitor { x: 1024, y: 0, w: 1280, h: 800, primary: true };
        assert_eq!(panel_rect(PanelPos::Top, mon2, 25), (1024, 0, 1280, 25));
        let st = panel_strut(PanelPos::Top, mon2, 2304, 800, 25);
        assert_eq!((st[2], st[8], st[9]), (25, 1024, 2303));
        // Dropdown anchors: below/above/beside, clamped.
        let mon = markhor_x11::Monitor { x: 0, y: 0, w: 1280, h: 800, primary: true };
        assert_eq!(dropdown_card_pos(PanelPos::Top, 100, 220, 160, mon, 25), (102, 29));
        assert_eq!(dropdown_card_pos(PanelPos::Bottom, 100, 220, 160, mon, 25), (102, 611));
        assert_eq!(dropdown_card_pos(PanelPos::Left, 100, 220, 160, mon, 44), (48, 100));
        assert_eq!(dropdown_card_pos(PanelPos::Right, 100, 220, 160, mon, 44), (1012, 100));
        assert_eq!(dropdown_card_pos(PanelPos::Top, 1200, 220, 160, mon, 25).0, 1054);
        assert_eq!(dropdown_card_pos(PanelPos::Left, 780, 220, 160, mon, 44).1, 634);
        // R166: primary on the right monitor.
        let mon2 = markhor_x11::Monitor { x: 1280, y: 0, w: 1280, h: 800, primary: true };
        assert_eq!(dropdown_card_pos(PanelPos::Top, 100, 220, 160, mon2, 25), (1382, 29));
        assert_eq!(dropdown_card_pos(PanelPos::Top, 1200, 220, 160, mon2, 25).0, 2334);
        assert_eq!(clock_hh_mm("Tue 8 Dec  21:37"), ("21".into(), "37".into()));
    }

    #[test]
    fn slider_math_and_track() {
        assert_eq!(slider_track(280, &markhor_theme::Metrics::default()), (14, 252));
        assert_eq!(slider_pct_at(14, 14, 252), 0);
        assert_eq!(slider_pct_at(266, 14, 252), 100);
        assert_eq!(slider_pct_at(140, 14, 252), 50);
        assert_eq!(slider_pct_at(-10, 14, 252), 0);
        assert_eq!(slider_knob_x(50, 14, 252), 140);
        assert_eq!(parse_slider_pct("slider:sound:42"), Some(42));
        assert_eq!(parse_slider_pct("sound-mute"), None);
        let m = markhor_theme::Metrics::default();
        let slider = Item { label: "Volume 42%".into(), action: "slider:sound:42".into(), enabled: true };
        assert_eq!(item_h(&slider, &m), m.menu_item_height + 2 * m.spacing_sm + 6); // r100fix1 spaced slider row
        assert_eq!(item_h(&sep(), &m), 9);
    }

    #[test]
    fn wifi_menu_items_real_states() {
        let nets = vec![
            markhor_core::WifiNetwork { ssid: "Home".into(), signal: 80, security: "WPA2".into(), active: true },
            markhor_core::WifiNetwork { ssid: "Cafe".into(), signal: 40, security: "--".into(), active: false },
        ];
        let items = summary(&wifi_menu_items(true, &nets));
        assert_eq!(items[0].1, "wifi-toggle");
        assert!(items[0].0.contains("Off"));
        assert!(items[2].0.contains("Home") && items[2].0.contains("80%"));
        assert_eq!(items[2].1, "wifi-net:0");
        assert!(items[3].0.contains("Cafe") && !items[3].0.contains("--"));
        assert_eq!(items.last().unwrap().1, "page:wifi");
        // Radio off, no networks: toggle offers On, honest
        // disabled empty row, Settings still reachable.
        let off = summary(&wifi_menu_items(false, &[]));
        assert!(off[0].0.contains("On"));
        assert!(!off[2].2);
        assert_eq!(off.last().unwrap().1, "page:wifi");
    }

    #[test]
    fn bt_and_sound_and_battery_items() {
        let devs = vec![
            markhor_core::BtDevice { name: "AirPods".into(), mac: "AA:BB".into(), connected: true, paired: true, kind: "Headphones".into(), trusted: true, battery: Some(80) },
            markhor_core::BtDevice { name: "Mouse".into(), mac: "CC:DD".into(), connected: false, paired: false, kind: "Mouse".into(), trusted: false, battery: None },
        ];
        let items = summary(&bt_menu_items(true, &devs));
        assert!(items[2].0.contains("Connected"));
        assert!(items[3].0.contains("Not paired"));
        assert_eq!(items.last().unwrap().1, "page:bluetooth");

        let sinks = vec![
            ("alsa.1".to_string(), "Speakers".to_string(), true),
            ("alsa.2".to_string(), "HDMI".to_string(), false),
        ];
        let items = summary(&sound_menu_items(Some(42), true, &sinks));
        assert_eq!(items[0].1, "slider:sound:42");
        assert!(items[0].0.contains("Muted"));
        assert_eq!(items[1].0, "Unmute");
        assert_eq!(items[3].1, "sink:0");
        assert_eq!(items.last().unwrap().1, "page:sound");
        // No volume backend: no dead slider row.
        let none = summary(&sound_menu_items(None, false, &[]));
        assert!(none.iter().all(|(_, a, _)| parse_slider_pct(a).is_none()));

        let batt = summary(&battery_menu_items(82, "Charging"));
        assert!(batt[0].0.contains("82%") && batt[0].0.contains("Charging"));
        // R12: out-of-range sysfs capacity clamps for display.
        assert!(summary(&battery_menu_items(101, "Full"))[0].0.contains("100%"));
        assert!(summary(&battery_menu_items(-3, "Discharging"))[0].0.contains("0%"));
        assert!(!batt[0].2);
        assert_eq!(batt.last().unwrap().1, "page:battery");
    }

    #[test]
    fn loading_and_timeout_rows_are_honest() {
        // Batch B: first open (no cache) shows scanning,
        // a timed-out backend says so — never a frozen menu
        // or a fake empty list.
        let items = summary(&wifi_menu_items_state(true, &[], MenuData::Loading));
        assert!(items[2].0.contains("Scanning"), "{:?}", items);
        assert!(!items[2].2);
        let items = summary(&wifi_menu_items_state(true, &[], MenuData::TimedOut));
        assert!(items[2].0.contains("timed out"), "{:?}", items);
        let items = summary(&bt_menu_items_state(true, &[], MenuData::Loading));
        assert!(items[2].0.contains("Scanning"), "{:?}", items);
        let items = summary(&sound_menu_items_state(None, false, &[], MenuData::Loading));
        assert!(items[0].0.contains("Loading"), "{:?}", items);
        assert!(items.iter().all(|(l, _, _)| !l.contains("No output control")));
        // Cached slider renders immediately while revalidating.
        let items = summary(&sound_menu_items_state(Some(42), false, &[], MenuData::Loading));
        assert_eq!(items[0].1, "slider:sound:42");
    }

    #[test]
    fn stay_open_classification() {
        for a in ["wifi-toggle", "wifi-net:0", "bt-toggle", "bt-dev:1", "sound-mute", "sink:0"] {
            assert!(stay_open_action(a), "{}", a);
        }
        for a in ["page:sound", "settings", "quit-app", "slider:sound:10"] {
            assert!(!stay_open_action(a), "{}", a);
        }
    }

    #[test]
    fn sni_items_have_no_status_dropdown() {
        for k in ["wifi", "bluetooth", "sound", "battery"] {
            assert!(is_status_menu_kind(k), "{k}");
        }
        for k in ["sni:org.kde.StatusNotifierItem-1", "clock", ""] {
            assert!(!is_status_menu_kind(k), "{k}");
        }
    }

    #[test]
    fn only_primary_button_activates_panel() {
        assert!(panel_primary_click(1));
        for d in [2, 3, 4, 5, 6, 7, 8, 9] {
            assert!(!panel_primary_click(d), "detail {d}");
        }
    }

    #[test]
    fn sni_kind_distinguishes_paths() {
        let a = sni_kind(":1.42", "/StatusNotifierItem");
        let b = sni_kind(":1.42", "/org/kdeconnect");
        assert_ne!(a, b);
        assert_eq!(parse_sni_kind(&a), Some((":1.42", "/StatusNotifierItem")));
        assert_eq!(parse_sni_kind("wifi"), None);
        assert!(!is_status_menu_kind(&a));
    }

    #[test]
    fn off_status_glyphs_get_slash() {
        for k in ["wifi", "bluetooth", "sound"] {
            assert!(status_off_slash(k, true), "{k}");
            assert!(!status_off_slash(k, false), "{k}");
        }
        assert!(!status_off_slash("battery", true));
        assert!(!status_off_slash("sni::1.1|/x", true));
    }

    #[test]
    fn status_icon_three_states() {
        // r300fix truth table.
        assert_eq!(wifi_icon_state(true, true), (false, false));
        assert_eq!(wifi_icon_state(false, true), (true, false));
        assert_eq!(wifi_icon_state(false, false), (true, true));
        assert_eq!(bt_icon_state(Some(true), false), (false, false));
        assert_eq!(bt_icon_state(Some(false), true), (false, false));
        assert_eq!(bt_icon_state(Some(false), false), (true, true));
        assert_eq!(bt_icon_state(None, false), (true, false));
    }

    #[test]
    fn sound_glyph_waves_by_level() {
        // Owner item 5 truth table.
        assert_eq!(sound_glyph(Some(0), false), "lucide:volume-x");
        assert_eq!(sound_glyph(Some(80), true), "lucide:volume-x");
        assert_eq!(sound_glyph(Some(20), false), "lucide:volume-1");
        assert_eq!(sound_glyph(Some(50), false), "lucide:volume-2");
        assert_eq!(sound_glyph(Some(100), false), "markhor:volume-3");
    }

    #[test]
    fn wifi_arcs_by_signal_and_state() {
        assert_eq!(wifi_arcs(Some(90), true), 3);
        assert_eq!(wifi_arcs(Some(50), true), 2);
        assert_eq!(wifi_arcs(Some(20), true), 1);
        assert_eq!(wifi_arcs(None, true), 3);
        assert_eq!(wifi_arcs(Some(90), false), 0);
        assert_eq!(wifi_arcs(None, false), 0);
    }

    #[test]
    fn mirror_updates_bar_sound_and_wifi_items() {
        let mk = |kind: &str| StatusItem {
            kind: kind.into(), label: String::new(), dim: true,
            off: true, sni: None, vol: Some(90), muted: false,
            signal: Some(80),
        };
        let mut items = vec![mk("sound"), mk("wifi")];
        mirror_sound_status(&mut items, Some(0), false);
        assert_eq!(items[0].vol, Some(0));
        assert!(!items[0].dim && !items[0].off);
        assert_eq!(sound_glyph(items[0].vol, items[0].muted),
            "lucide:volume-x");
        mirror_sound_status(&mut items, Some(20), false);
        assert_eq!(sound_glyph(items[0].vol, items[0].muted),
            "lucide:volume-1");
        mirror_wifi_status(&mut items, false);
        assert!(items[1].dim && items[1].off);
        assert_eq!(items[1].signal, None);
        mirror_wifi_status(&mut items, true);
        assert!(items[1].dim && !items[1].off);
    }

    #[test]
    fn spotlight_ink_bbox_centred_on_slot() {
        let (lx, ly, r, hx1, hy1, hx2, hy2) = spotlight_geom(100.0, 50.0);
        // Ink bbox: lens left/top (minus half the ring
        // stroke) to the handle tip cap's projection.
        let cap = SPOT_HANDLE_W / 2.0 * std::f64::consts::FRAC_1_SQRT_2;
        let (min_x, max_x) = (lx - r - SPOT_RING_W / 2.0, hx2 + cap);
        let (min_y, max_y) = (ly - r - SPOT_RING_W / 2.0, hy2 + cap);
        assert!(((min_x + max_x) / 2.0 - 100.0).abs() < 0.05,
            "bbox x centre {}", (min_x + max_x) / 2.0);
        assert!(((min_y + max_y) / 2.0 - 50.0).abs() < 0.05,
            "bbox y centre {}", (min_y + max_y) / 2.0);
        // Square ink extent matching the neighbouring
        // 16 px panel glyphs' weight (14.3 px), bold ring
        // and a short thick handle at exactly 45 degrees
        // whose root sits on the ring centreline.
        assert!(((max_x - min_x) - (max_y - min_y)).abs() < 0.05);
        assert!((max_x - min_x) > 14.0 && (max_x - min_x) < 14.6,
            "ink extent {}", max_x - min_x);
        assert!(SPOT_RING_W >= 2.3 && SPOT_HANDLE_W > SPOT_RING_W);
        assert!(((hx2 - hx1) - (hy2 - hy1)).abs() < 1e-9, "handle not at 45 degrees");
        let root = ((hx1 - lx).powi(2) + (hy1 - ly).powi(2)).sqrt();
        assert!((root - r).abs() < 1e-9, "handle root off ring centreline: {root}");
        // Visible handle past the ring's outer edge is
        // short (~5.2 px), not a generic-search tail.
        let tip = ((hx2 - lx).powi(2) + (hy2 - ly).powi(2)).sqrt()
            + SPOT_HANDLE_W / 2.0;
        let visible = tip - (r + SPOT_RING_W / 2.0);
        assert!(visible > 4.8 && visible < 5.6, "visible handle {visible}");
    }

    #[test]
    fn nmcli_wifi_state_parse() {
        assert_eq!(parse_nmcli_wifi_state("wlan0:wifi:connected\n"),
            Some((true, true)));
        assert_eq!(parse_nmcli_wifi_state("eth0:ethernet:connected\nwlan0:wifi:unavailable\n"),
            Some((false, false)));
        assert_eq!(parse_nmcli_wifi_state("wlan0:wifi:disconnected\n"),
            Some((false, true)));
        assert_eq!(parse_nmcli_wifi_state("eth0:ethernet:connected\n"), None);
    }

    #[test]
    fn wireless_signal_parse() {
        let t = "Inter-| sta-|   Quality\n face | tus | link level noise\n wlan0: 0000   56.  -40.  -256\n";
        assert_eq!(parse_wireless_signal(t), Some(80));
        assert_eq!(parse_wireless_signal(""), None);
    }

    #[test]
    fn pending_backend_timeout_policy() {
        // §5.3: service 5 s, network join/pair 10 s; a hung
        // backend frees the menu instead of wedging it.
        assert_eq!(pending_timeout_ms("wifi-connect"), 10_000);
        assert_eq!(pending_timeout_ms("sound-mute"), 5_000);
        assert!(!pending_expired("bt-connect", 9_999));
        assert!(pending_expired("bt-connect", 10_000));
    }

    #[test]
    fn published_fingerprint_sees_label_and_enabled() {
        let mk = |label: &str, enabled: bool| vec![PubMenu {
            title: "Edit".into(),
            items: vec![PubItem { label: label.into(), enabled }],
        }];
        let base = published_menus_fingerprint(&mk("Undo", true));
        assert_eq!(base, published_menus_fingerprint(&mk("Undo", true)));
        assert_ne!(base, published_menus_fingerprint(&mk("Undo Typing", true)));
        assert_ne!(base, published_menus_fingerprint(&mk("Undo", false)));
    }
}
