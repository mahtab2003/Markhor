// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-dock — the Dock. A floating, translucent, centred bar at the bottom
//! of the screen with: pinned apps (defaults shipped in code, overridable
//! in dock.toml), running apps with indicator dots, a separator, and a
//! Trash item. Icons come from the active icon theme (WhiteSur) through
//! markhor-render's cache. Pointer proximity magnifies icons, hovering shows a
//! label, dragging the top edge resizes the Dock (persisted to dock.toml),
//! and items use the hand cursor. Clicking a running app activates it via
//! the WM; clicking a pinned app launches or activates it.

use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;

use markhor_theme::{LiveTheme, Rgba};

type Conn = markhor_x11::Conn;

/// Separator slot width (v0.0.31, owner defect "trash icon way
/// too left"): ODD, so the 1 px separator line sits exactly on
/// the slot centre and the gap from the line to the icon on
/// each side is identical. The old 12 px slot put the line at
/// +5 (centre 5.5 of 12): 9 px to the last app, 10 px to Trash.
const SEP_SLOT_W: i32 = 13;
/// Card inset inside the bar window (shadow room), each side.
const CARD_INSET: i32 = 4;

/// R5 keyboard Dock navigation: step `delta` items from
/// `cur`, wrapping, skipping separators. None when no
/// actionable item exists. Pure.
fn kb_step(separators: &[bool], cur: Option<usize>, delta: i32) -> Option<usize> {
    let n = separators.len() as i32;
    if n == 0 || separators.iter().all(|s| *s) {
        return None;
    }
    let start = cur.map(|c| c as i32).unwrap_or(if delta < 0 { 0 } else { -1 });
    for k in 1..=n {
        let i = (start + delta.signum() * k).rem_euclid(n);
        if !separators[i as usize] {
            return Some(i as usize);
        }
    }
    None
}

/// Pure Dock geometry (v0.0.31): given per-item slot widths
/// (icon size, or SEP_SLOT_W for separators), the dock padding
/// and inter-slot gap, returns (total bar width, slot x/width
/// list in bar coordinates). The card fills the bar
/// (0, 0, total, height) in EVERY state — see dock_card_y_h —
/// so the first/last slots sit exactly
/// CARD_INSET + `padding` inside the card on BOTH sides.
///
/// r300fix3 (owner photo: "Dock square uneven"): the end
/// inset used to depend on compositor AND magnification
/// state, because comp-on drew the card inset (4, 2,
/// total-8, height-8) inside the bar while comp-off filled
/// it, and magnification added +7 end padding. Measured at
/// the defaults (icon 48, padding 4): end inset 4 / 11 /
/// 8 / 15 px and icon top gap 2 / 2 / 7 / 7 px across
/// (comp-on, comp-off) x (mag off, mag on) — cramped
/// square ends on the real (comp-on) desktop, empty end
/// caps comp-off with magnification, and the top gap never
/// matching either. One structure now: the shadow margin
/// (mg/headroom in map_rect) already surrounds the bar, so
/// the card needs no second inset; end inset is a constant
/// CARD_INSET + dock_end_padding = 10 px at defaults and
/// the icon top gap 8 px (dock_height), whatever the
/// compositor/magnification state. A magnified edge icon's
/// slot grows with the card, so its inset stays 10 px and
/// its art inset inside the slot grows — no clipping.
/// Pure; magnification kept in the signature for callers.
fn dock_end_padding(padding: i32, _magnification: bool) -> i32 {
    padding.max(0) + 2
}

/// Bar thickness (card height — the card fills the bar).
/// Sized from the icon+dot group so the resting icon top
/// gap matches the end inset's scale at any padding:
/// group = base + dot row less its 2 px, plus
/// 2*(padding+2) of breathing room; dock_icon_top's
/// downward bias then gives top gap padding+4 (8 px at
/// defaults) and bottom group gap padding (4 px), the
/// same in comp-on and comp-off. The old height
/// (base + 2*padding + dot) squeezed the comp-on card to
/// height-8, leaving a 2 px top gap. Pure.
fn dock_height(base: i32, padding: i32, dot_row: i32) -> i32 {
    base + (dot_row - 2).max(0) + 2 * (padding.max(0) + 2)
}

/// Corner radius actually drawn/shaped: the user's
/// dock_radius token, clamped to half the card thickness
/// so fill, stroke, shadow and BOUNDING shape always
/// agree on the same rounded ends (a token past half the
/// thickness shaped pill ends but painted square-ish
/// corners past the shape). Pure.
fn dock_card_radius(token: f64, height: i32) -> f64 {
    token.max(0.0).min(height.max(0) as f64 / 2.0)
}

fn dock_geometry(padding: i32, gap: i32, widths: &[i32]) -> (i32, Vec<(i32, i32)>) {
    let content: i32 = widths.iter().sum::<i32>()
        + gap * (widths.len().saturating_sub(1) as i32);
    let total = 2 * CARD_INSET + 2 * padding + content;
    let mut slots = Vec::with_capacity(widths.len());
    let mut cx = CARD_INSET + padding;
    for &w in widths {
        slots.push((cx, w));
        cx += w + gap;
    }
    (total, slots)
}

/// v0.0.180 (owner screenshot): icon row sat high in the
/// card (top gap 10, bottom gap 16 comp-off) because the
/// icon top was padding+2 while the dot row added its
/// height only below. Centre the icon+dot GROUP in the
/// card: group = base icon + dot row (less the 2 px the
/// dot itself sits inside that row), top gap == bottom
/// gap. Magnified icons grow UP from the resting bottom
/// edge (macOS), so the dot row never moves.
/// r300fix3: the card fills the bar (0..height) in every
/// state. Comp-on used to inset it (2..height-6) for the
/// shadow on top of the mg shadow margin that already
/// surrounds the bar in map_rect — double-counting that
/// squeezed the vertical padding (2 px icon top gap) and
/// made the ends' inset differ from comp-off. `mg` is
/// kept in the signature for callers; it no longer moves
/// the card.
fn dock_card_y_h(height: i32, _mg: i32) -> (i32, i32) {
    (0, height)
}
fn dock_icon_top(height: i32, mg: i32, base: i32, sz: i32, dot_row: i32) -> i32 {
    let (cy, ch) = dock_card_y_h(height, mg);
    let group = base + (dot_row - 2).max(0);
    // v0.0.224 (owner: icons "a bit upward"): the
    // icon+dot GROUP was centred, so the icon mass sat
    // high with the whole dot row below it. Bias the
    // resting top down by a fifth of the dot-row token
    // (+2 px at the default 10). r300fix3: the same bias
    // in comp-on and comp-off (the card no longer moves
    // with mg) — at defaults (dock_height 68, group 56)
    // the resting top gap is 8 px and the bottom group
    // gap 4 px in every state, against a 10 px end
    // inset. Dot derives from this fn, so dot-to-icon
    // spacing is unchanged; magnified icons grow up
    // from the resting bottom (headroom unchanged and
    // still sufficient).
    let bias = (dot_row.max(0) / 5).min(4);
    let resting = cy + ((ch - group) / 2).max(0) + bias;
    // v0.0.211: NO clamp to the card top. A magnified icon
    // grows UP from its resting bottom edge into the window
    // headroom (dock_headroom); clamping the top to the card
    // pushed the overflow out of the card bottom, where it
    // clipped at the screen edge (owner RDP defect, icon 54
    // + magnification). Negative = above the card, by design.
    resting + base - sz
}
fn dock_dot_y(height: i32, mg: i32, base: i32, dot_row: i32) -> f64 {
    // Dot centre inside the dot row under the resting icon.
    (dock_icon_top(height, mg, base, base, dot_row) + base) as f64
        + (dot_row as f64) / 2.0
}

/// v0.0.211: extra window height ABOVE the card when
/// magnification is enabled, so the largest magnified icon
/// (base + ceil(base * dock_magnification)) fits in full
/// with spacing_sm to spare. The card itself never moves:
/// the window grows upward by exactly this much and every
/// bar-relative coordinate shifts down by it inside the
/// window. Zero when magnification is off (resting geometry
/// byte-identical to before).
fn dock_headroom(base: i32, magnification: bool, dock_magnification: f64, spacing_sm: i32) -> i32 {
    if !magnification {
        return 0;
    }
    ((base as f64 * dock_magnification.clamp(0.0,0.6)).ceil() as i32).max(0) + spacing_sm.max(0) + 4 // R52 shadow room
}

/// Bar-relative rects of the icons that protrude above the
/// card top (magnified past the resting top gap). These are
/// unioned into the BOUNDING and INPUT shapes: without them
/// the protruding part of a magnified icon is clipped by
/// the card shape comp-off and unclickable everywhere.
/// `slots`/`sizes` are the magnified slot layout; separators
/// never protrude.
fn protruding_icon_rects(
    slots: &[(i32, i32)],
    separators: &[bool],
    height: i32,
    mg: i32,
    base: i32,
    dot_row: i32,
) -> Vec<(i32, i32, i32, i32)> {
    let (cy, _) = dock_card_y_h(height, mg);
    let mut out = Vec::new();
    for (i, &(cx, sz)) in slots.iter().enumerate() {
        if separators.get(i).copied().unwrap_or(false) || sz <= base {
            continue;
        }
        let iy = dock_icon_top(height, mg, base, sz, dot_row);
        if iy < cy {
            // Expand 3 px: icon art + its soft shadow sit
            // inside the slot, and a shape exactly on the
            // slot edge clipped magnified edge icons
            // (owner r300 verdict).
            out.push((cx - 3, iy - 3, sz + 6, sz + 6));
        }
    }
    out
}

/// Corner radius of a magnified icon's BOUNDING rect and of
/// the comp-off surface bump painted behind its protruding
/// part — the two must agree or shaped-but-unpainted pixels
/// render black on the bare server.
fn icon_shape_radius(sz: i32) -> i32 {
    // Was sz/4: the BOUNDING shape's rounded corners
    // cut into square-ish icon art (Finder face) at
    // magnification — the visible "clipped edge icon".
    // The shape only needs to not be a hard rectangle;
    // the art carries its own corners.
    (sz / 10).clamp(4, 8)
}

/// v0.1.4 pure: magnification target size for one icon.
/// Cosine falloff (as before), but FLOAT: the display size
/// eases toward this, so motion is interpolation, not the
/// old instant integer step per motion event. `mag` is the
/// dock_magnification token (0.5 = +50% at the pointer).
fn magnification_target(base: i32, mag: f64, pointer_x: f64, centre_x: f64) -> f64 {
    let base = base as f64;
    let range = base * 2.2;
    let dist = (pointer_x - centre_x).abs();
    if dist >= range || mag <= 0.0 {
        return base;
    }
    let t = 1.0 - dist / range;
    let falloff = 0.5 - 0.5 * (std::f64::consts::PI * t).cos();
    base * (1.0 + mag.clamp(0.0, 0.6) * falloff) // §3.5: 1.6x max
}

/// v0.1.4 pure: one exponential-approach step; snaps inside
/// `eps` so settled animation is exactly settled (zero idle
/// frames). Returns (value, settled).
fn approach(value: f64, target: f64, alpha: f64, eps: f64) -> (f64, bool) {
    if (target - value).abs() <= eps || alpha >= 1.0 {
        (target, true)
    } else {
        (value + (target - value) * alpha, false)
    }
}

/// §3.7 pure: one dock-magnification spring step
/// (stiffness ~170, damping ~22, semi-implicit Euler with
/// substeps so a long frame cannot destabilise it). Icons
/// scale by cursor distance and neighbours displace through
/// the same spring — no layout jump of the dock frame.
/// Returns (value, velocity, settled); settled snaps exact
/// so a resting dock owes zero animation frames.
fn spring_step(value: f64, vel: f64, target: f64, dt_ms: f64) -> (f64, f64, bool) {
    if dt_ms <= 0.0 {
        return (value, vel, (target - value).abs() <= 0.3 && vel.abs() < 5.0);
    }
    // R144: substeps capped at 16 made dt/step grow with
    // the frame gap — after a suspend/hitch (dt seconds,
    // x3 magnification speed) the semi-implicit spring
    // diverged to 1e16 px icon sizes. Keep dt/step <=
    // 4 ms and cap integrated time at 2 s (settled by
    // then anyway).
    let dt_ms = dt_ms.min(2000.0);
    let steps = ((dt_ms / 4.0).ceil() as usize).clamp(1, 512);
    let dt = (dt_ms / 1000.0) / steps as f64;
    let (mut x, mut v) = (value, vel);
    for _ in 0..steps {
        let a = 170.0 * (target - x) - 22.0 * v;
        v += a * dt;
        x += v * dt;
    }
    if (target - x).abs() <= 0.3 && v.abs() < 5.0 {
        (target, 0.0, true)
    } else {
        (x, v, false)
    }
}

/// §5.3 pure: parse the process-group id out of
/// /proc/<pid>/stat. The comm field may contain spaces and
/// parens, so fields are counted after the LAST ')'.
fn parse_proc_stat_pgid(stat: &str) -> Option<i32> {
    let rest = stat.rsplit_once(')')?.1;
    // rest fields: state ppid pgrp ...
    rest.split_whitespace().nth(2)?.parse().ok()
}

/// §5.3 pure: Force Quit may kill a process GROUP only when
/// it is provably not init, not the Dock itself, and not
/// the Dock's own group (which would take the session's
/// shell down with the wedged app).
fn force_quit_pgid(pid: i32, pgid: i32, self_pid: i32, self_pgid: i32) -> Option<i32> {
    if pid <= 1 || pgid <= 1 || pid == self_pid || pgid == self_pgid {
        None
    } else {
        Some(pgid)
    }
}

/// v0.1.4 pure: launch-bounce lift (px above resting) at
/// `elapsed_ms`. One period = up and back (sin), amplitude
/// decays gently per bounce; 0 when intensity/period is 0.
/// When a launch bounce ends (pure): the app running
/// ends it only after TWO full periods — a fast
/// first-party app maps in <200 ms, before the first
/// lift peaks at half a period, so the icon visibly
/// never moved (owner r300: "opening icons stick /
/// don't jump"). The cap still stops a failed launch.
fn bounce_should_end(elapsed_ms: u64, period_ms: u64, running: bool) -> bool {
    let cap = (period_ms.max(1) * 6).min(5000);
    elapsed_ms > cap || (running && elapsed_ms >= period_ms.max(1) * 2)
}

fn bounce_lift(elapsed_ms: f64, period_ms: u64, base: i32, intensity: f64) -> f64 {
    if period_ms == 0 || intensity <= 0.0 || elapsed_ms < 0.0 {
        return 0.0;
    }
    let n = (elapsed_ms / period_ms as f64).floor();
    let phase = (elapsed_ms / period_ms as f64).fract();
    let amp = base as f64 * 0.5 * intensity * 0.85f64.powf(n.min(6.0));
    amp * (std::f64::consts::PI * phase).sin().max(0.0)
}

/// v0.1.4 pure: opaque colour of `fg` at `alpha` over `bg`
/// (the comp-off Dock opacity approximation).
fn blend_over(fg: Rgba, bg: (f64, f64, f64), alpha: f64) -> Rgba {
    let a = alpha.clamp(0.0, 1.0);
    Rgba(fg.0 * a + bg.0 * (1.0 - a), fg.1 * a + bg.1 * (1.0 - a), fg.2 * a + bg.2 * (1.0 - a), 1.0)
}

/// Owner QEMU test 2026-12-19, icon click toggle (pure):
/// what a LEFT click on a running app's icon does. Minimised
/// restores, the focused app on this desktop minimises, and
/// everything else (inactive, or active on another desktop)
/// activates. The context menu's Open never toggles — the
/// caller only consults this for a direct icon click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DockClick {
    Activate,
    Minimise,
    Restore,
}
fn dock_click_action(active: bool, minimised: bool, on_current_desktop: bool) -> DockClick {
    if minimised {
        DockClick::Restore
    } else if active && on_current_desktop {
        DockClick::Minimise
    } else {
        DockClick::Activate
    }
}

/// Owner QEMU test 2026-12-19, floating Dock menu (pure):
/// top-left for a menu card of `card_w`x`card_h` anchored
/// directly above the clicked icon — centred on the icon,
/// its bottom exactly `gap` px above `anchor_top` (the Dock
/// card top, or the protruding magnified icon's top), and
/// clamped inside the screen by `edge`. The old code opened
/// at a fixed `click_y - 190` whatever the menu height was,
/// so a 62 px menu floated 93 px above the Dock and 98 px
/// off the icon's centre (measured, scripts/
/// dock-scroll-toggle-proof.py baseline).
fn dock_menu_origin(
    icon_cx: i32,
    anchor_top: i32,
    card_w: i32,
    card_h: i32,
    gap: i32,
    screen_w: i32,
    screen_h: i32,
    edge: i32,
) -> (i32, i32) {
    let x = (icon_cx - card_w / 2)
        .clamp(edge, (screen_w - card_w - edge).max(edge));
    let y = (anchor_top - gap.max(0) - card_h)
        .clamp(edge, (screen_h - card_h - edge).max(edge));
    (x, y)
}

/// Owner QEMU test 2026-12-19, Dock flicker while scrolling
/// (pure): has the EWMH client list actually changed?
/// markhor-wm's focus() rewrote _NET_CLIENT_LIST with the
/// same value on every client press — wheel ticks included —
/// and X fires PropertyNotify for a same-value rewrite, so
/// the Dock rescanned every .desktop file and repainted per
/// scroll tick (measured 60 draws for 40 ticks). Order does
/// not matter to the Dock's items, so compare as sets.
fn client_list_changed(old: &[u32], new: &[u32]) -> bool {
    old.len() != new.len() || old.iter().any(|w| !new.contains(w))
}

fn rects_intersect(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}

/// v0.0.211 auto-hide band test (pure): is any viewable,
/// non-excluded client window intersecting the Dock band
/// (bottom strip across the Dock's x-range)? Clients are
/// (x, y, w, h, viewable, excluded) in root coordinates;
/// excluded = the Dock/label themselves, shell ABOVE
/// windows and the desktop, filtered by the caller.
fn band_occupied(band: (i32, i32, i32, i32), clients: &[(i32, i32, i32, i32, bool, bool)]) -> bool {
    clients
        .iter()
        .any(|&(x, y, w, h, viewable, excluded)| {
            viewable && !excluded && rects_intersect(band, (x, y, w, h))
        })
}

/// v0.0.211 auto-hide decision (pure): (should_hide, reason).
/// Reveal zone is dock_reveal_zone_px tall at the screen
/// bottom (was a 5 px strip the host Dock could cover in
/// RDP). Pointer on the Dock itself also reveals. And the
/// Dock never hides while its band is clear of client
/// windows — with only floating windows on screen there is
/// nothing to get out of the way of (macOS behaviour, owner
/// defect: Dock stayed hidden over an empty desktop).
fn autohide_decision(
    pointer_y: i32,
    screen_h: i32,
    reveal_zone_px: i32,
    pointer_on_dock: bool,
    band_occupied: bool,
) -> (bool, &'static str) {
    if pointer_on_dock {
        (false, "pointer-on-dock")
    } else if pointer_y >= screen_h - reveal_zone_px.max(1) {
        (false, "pointer-in-reveal-zone")
    } else if !band_occupied {
        (false, "band-clear")
    } else {
        (true, "pointer-away-band-occupied")
    }
}

/// v0.0.225 (owner: Dock taking area / over fullscreen):
/// the whole visibility decision in one pure place.
/// - Fullscreen client active: macOS hides the Dock
///   regardless of the autohide setting; it reveals only
///   while the pointer is on the Dock or in the bottom
///   reveal zone (scoped to the Dock's x-range by the
///   caller — a pointer parked at a bottom corner in RDP
///   must not keep it over the content), and hides again
///   as soon as the pointer leaves.
/// - Autohide on: the v0.0.211 decision.
/// - Otherwise: stay shown (None = no autohide management;
///   the caller unhides a Dock left hidden by fullscreen).
/// `pointer_on_dock` must come from LIVE root pointer
/// coordinates, not the last MotionNotify: a missed
/// LeaveNotify (RDP focus/edge transitions) left pointer_x
/// stale and the Dock stayed over a maximised window.
fn dock_visibility_decision(
    autohide: bool,
    fullscreen_active: bool,
    pointer_y: i32,
    screen_h: i32,
    reveal_zone_px: i32,
    pointer_in_reveal_zone: bool,
    pointer_on_dock: bool,
    band_occupied: bool,
) -> Option<(bool, &'static str)> {
    if fullscreen_active {
        if pointer_on_dock {
            Some((false, "fullscreen-pointer-on-dock"))
        } else if pointer_in_reveal_zone {
            Some((false, "fullscreen-reveal-zone"))
        } else {
            Some((true, "fullscreen-hidden"))
        }
    } else if autohide {
        // Reveal-zone membership already implies the
        // pointer is at the bottom edge inside the Dock's
        // x-range; feed autohide_decision a y that says so.
        let py = if pointer_in_reveal_zone {
            screen_h - 1
        } else {
            pointer_y.min(screen_h - reveal_zone_px.max(1) - 1)
        };
        Some(autohide_decision(py, screen_h, reveal_zone_px, pointer_on_dock, band_occupied))
    } else {
        None
    }
}

/// Root property markhor-launcher publishes while Markpad is open
/// (v0.0.31, owner defect "dock is showing in launchpad"): the
/// Dock unmaps itself while this is 1 and remaps when it
/// clears. Moonlight does NOT set it (macOS keeps the Dock
/// visible under Moonlight; Mission Deck likewise).

const LAUNCHPAD_OPEN_ATOM: &[u8] = b"_MARKHOR_LAUNCHPAD_OPEN";

/// 2026-12-20 audit S4-025/026: the largest icon size at or
/// below `configured` whose resting bar fits `avail` px
/// (screen minus edge margins). macOS shrinks the Dock when
/// items overflow; the old layout kept the configured size, so
/// 20 pins at 64 px on 1280 put the bar at X=-134 with Trash
/// and both ends unreachable. Never below 16 px (past that the
/// icons stop being targets; a bar that still cannot fit at
/// 16 px is centred and honestly overflows). `reserve` is the
/// fraction of the bar kept free for magnification growth.
fn fitted_icon_size(configured: i32, icons: usize, separators: usize, padding: i32, gap: i32, avail: i32, reserve: f64) -> i32 {
    if icons == 0 {
        return configured;
    }
    let slots = icons + separators;
    let fixed = 2 * CARD_INSET + 2 * padding
        + separators as i32 * SEP_SLOT_W
        + gap * (slots.saturating_sub(1) as i32);
    let budget = (avail as f64 * (1.0 - reserve.clamp(0.0, 0.5))) as i32;
    // Only pay the magnification reserve when shrinking is
    // actually needed; a bar that fits at the configured size
    // keeps it byte-identical.
    if fixed + icons as i32 * configured <= avail {
        return configured;
    }
    let fit = (budget - fixed) / icons as i32;
    // R12: configured can be below the 16 px floor (dock_min_icon
    // token sanitises to 8..=256); clamp(16, 8) panicked and
    // killed the Dock for a small-icon user with many pins.
    fit.clamp(16.min(configured), configured)
}

/// S4-016 drag reorder: move the element at `from` so it lands
/// at `to` (both clamped), returning the new index. Pure, so
/// the swap-while-dragging logic is unit-tested.
fn reorder_move<T>(v: &mut Vec<T>, from: usize, to: usize) -> usize {
    if v.is_empty() {
        return 0;
    }
    let from = from.min(v.len() - 1);
    let to = to.min(v.len() - 1);
    if from != to {
        let it = v.remove(from);
        v.insert(to, it);
    }
    to
}

/// S4-017/018: classify an XDND-dropped path. A .desktop file
/// whose id the app scan knows pins as an APP; anything else
/// that exists pins as a file/folder right of the separator.
#[derive(Debug, PartialEq)]
enum DropPin {
    App(String),
    File(String),
}
fn classify_drop(path: &std::path::Path, known_ids: &[String]) -> Option<DropPin> {
    if !path.exists() {
        return None;
    }
    if path.extension().map(|e| e == "desktop").unwrap_or(false) {
        if let Some(stem) = path.file_stem().map(|s| s.to_string_lossy().to_string()) {
            if known_ids.iter().any(|i| i == &stem) {
                return Some(DropPin::App(stem));
            }
        }
    }
    Some(DropPin::File(path.to_string_lossy().to_string()))
}

/// S4-016: fold a dragged (visible) order back into the
/// configured list without dropping entries that are not
/// currently visible (a missing Firefox pin, a file on an
/// unmounted disk) — they keep their old relative slots.
fn merge_order(configured: &[String], visible_order: &[String]) -> Vec<String> {
    let mut out: Vec<String> = visible_order.to_vec();
    for (i, id) in configured.iter().enumerate() {
        if !out.contains(id) {
            out.insert(i.min(out.len()), id.clone());
        }
    }
    out
}

#[derive(Clone, Debug)]
struct DockItem {
    id: String,
    label: String,
    icon: String,
    categories: String,
    exec: Option<Vec<String>>,
    /// The full .desktop entry when this item came from a scan
    /// (v0.0.12 item N3: launches go through launch_entry so
    /// Terminal=/TryExec=/field codes are honoured).
    entry: Option<markhor_core::apps::AppEntry>,
    action: Option<String>, // "launchpad" | "trash"
    /// Item P5b: a pinned FILE (right of the separator); opens
    /// via xdg-open. None for app items.
    file: Option<String>,
    running_win: Option<Window>,
    running: bool,
    separator: bool,
}

struct DockCfg {
    icon_size: Option<i32>,
    magnification: bool,
    show_running: bool,
    /// S4-003: running-indicator DOTS, separate from
    /// show_running (which adds unpinned running apps).
    show_indicators: bool,
    autohide: bool,
    show_recents: bool,
    /// Batch 5: Downloads stack item (dock.toml show_stack).
    show_stack: bool,
    autohide_delay_ms: i64,
    /// Owner items 26/28: dock.toml position =
    /// "bottom" (default) | "left" | "right" | "top".
    /// Vertical/horizontal follows the edge.
    position: String,
    /// dock.toml reserve_space = true: publish an EWMH
    /// strut so the WM work area excludes the dock band
    /// on whichever edge it sits (default overlay).
    reserve_space: bool,
    pinned: Vec<String>,
    /// Item P5b: pinned file paths (right of the separator).
    files: Vec<String>,
}

fn load_cfg(metrics_default_icon: i32) -> DockCfg {
    let v = markhor_core::read_toml_json(&markhor_core::config_file("dock.toml"));
    let pinned = v
        .get("pinned")
        .and_then(|p| p.as_array())
        .map(|a| a.iter().filter_map(|s| s.as_str().map(|s| s.to_string())).collect::<Vec<_>>())
        .filter(|a: &Vec<String>| !a.is_empty())
        .unwrap_or_else(|| {
            vec![
                "files".into(),
                "launchpad".into(),
                "terminal".into(),
                "browser".into(),
                "settings".into(),
            ]
        });
    let _ = metrics_default_icon;
    DockCfg {
        icon_size: v.get("icon_size").and_then(|i| i.as_i64())
            .map(|i| i.clamp(8, 256) as i32),
        magnification: v.get("magnification").and_then(|b| b.as_bool()).unwrap_or(false),
        show_running: v.get("show_running").and_then(|b| b.as_bool()).unwrap_or(true),
        show_indicators: v.get("show_indicators").and_then(|b| b.as_bool()).unwrap_or(true),
        autohide: v.get("autohide").and_then(|b| b.as_bool()).unwrap_or(false),
        show_recents: v.get("show_recents").and_then(|b| b.as_bool()).unwrap_or(true),
        show_stack: v.get("show_stack").and_then(|b| b.as_bool()).unwrap_or(true),
        autohide_delay_ms: v.get("autohide_delay_ms").and_then(|b| b.as_i64()).unwrap_or(0).clamp(0, 5000),
        position: match v.get("position").and_then(|p| p.as_str()).unwrap_or("bottom") {
            "left" => "left".into(),
            "right" => "right".into(),
            "top" => "top".into(),
            _ => "bottom".into(),
        },
        reserve_space: v.get("reserve_space").and_then(|b| b.as_bool()).unwrap_or(false),
        pinned,
        files: v
            .get("files")
            .and_then(|p| p.as_array())
            .map(|a| a.iter().filter_map(|s| s.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default(),
    }
}

fn save_cfg(cfg: &DockCfg) {
    // Merge into the existing dock.toml: Settings owns other
    // keys in the same file (minimise_effect, show_recents,
    // autohide_delay_ms) and a replace would silently erase
    // them (found in the item-I pass).
    let path = markhor_core::config_file("dock.toml");
    let mut v = markhor_core::read_toml_json(&path);
    if !v.is_object() {
        v = serde_json::json!({});
    }
    let obj = v.as_object_mut().unwrap();
    obj.insert("icon_size".into(), serde_json::json!(cfg.icon_size));
    obj.insert("magnification".into(), serde_json::json!(cfg.magnification));
    obj.insert("show_running".into(), serde_json::json!(cfg.show_running));
    obj.insert("show_indicators".into(), serde_json::json!(cfg.show_indicators));
    obj.insert("autohide".into(), serde_json::json!(cfg.autohide));
    obj.insert("position".into(), serde_json::json!(cfg.position));
    obj.insert("pinned".into(), serde_json::json!(cfg.pinned));
    obj.insert("files".into(), serde_json::json!(cfg.files));
    let _ = markhor_core::write_toml_json(&path, &v);
}

fn theme_cursor_name(dock: &Dock) -> String {
    dock.theme.theme.cursor_theme.clone()
}

/// R153: resolve a Dock menu's target by identity, not
/// index. Items rebuild while a menu is open (client-list
/// change, trash poll, config reload), so a stored index
/// could point at a different app by the time Quit /
/// unpin / Open is clicked.
fn resolve_menu_index(items: &[(String, Option<String>)],
                      key: &(String, Option<String>)) -> Option<usize> {
    items.iter().position(|(id, file)| id == &key.0 && file == &key.1)
}

fn pin_spec(id: &str) -> Option<DockItem> {
    let item = |label: &str, icon: &str, exec: Option<Vec<String>>, action: Option<&str>| DockItem {
        id: id.to_string(),
        label: label.to_string(),
        icon: icon.to_string(),
        categories: String::new(),
        exec,
        entry: None,
        action: action.map(|s| s.to_string()),
        file: None,
        running_win: None,
        running: false,
        separator: false,
    };
    match id {
        "files" => Some(item("Minder", "markhor-files", Some(vec!["markhor-files".into()]), None)),
        "launchpad" => Some(item("Markpad", "launchpad", None, Some("launchpad"))),
        "terminal" => {
            let term = ["markhor-terminal", "xfce4-terminal", "gnome-terminal", "kgx", "xterm"]
                .iter()
                .find(|t| markhor_core::which(t))
                .map(|s| s.to_string())
                .unwrap_or_else(|| "xterm".into());
            Some(item("Terminal", "markhor-terminal", Some(vec![term]), None))
        }
        "firefox" => {
            // Resolve whichever Firefox the system actually has
            // (v0.0.161: the VPS had none installed and the pin
            // exec'd a missing binary). Fall back to "firefox"
            // so the failure notification can name it.
            // v0.0.249 (.67 smoke): no Firefox installed =
            // no pin at all, never a dead icon. Installing
            // it later brings the pin back on the next
            // items rebuild.
            let bin = ["firefox", "firefox-esr"]
                .iter()
                .find(|b| markhor_core::apps::exe_exists(b))
                .map(|s| s.to_string())?;
            Some(item("Firefox", "firefox", Some(vec![bin]), None))
        }
        "settings" => Some(item("Settings", "markhor-settings", Some(vec!["markhor-settings".into()]), None)),
        "browser" => {
            // r100fix1: the default browser pin resolves
            // whichever browser is installed, Chrome first
            // (owner: Chrome not showing in the Dock — the
            // old default pin was Firefox-only and vanished
            // when Firefox was absent).
            let apps = markhor_core::apps::scan();
            ["google-chrome", "chromium", "chromium-browser",
             "brave-browser", "firefox", "firefox-esr"]
                .iter()
                .find_map(|want| apps.iter().find(|a| {
                    a.id == *want
                        || a.exec.first().map(|e| {
                            e.rsplit('/').next().unwrap_or(e) == *want
                        }).unwrap_or(false)
                }))
                .map(|a| DockItem {
                    id: a.id.clone(),
                    label: a.name.clone(),
                    icon: a.icon.clone(),
                    categories: a.categories.clone(),
                    exec: Some(a.exec.clone()),
                    entry: Some(a.clone()),
                    action: None,
                    file: None,
                    running_win: None,
                    running: false,
                    separator: false,
                })
        }
        _ => {
            // Any other id is a .desktop id, matched
            // robustly: exact id, then normalised id /
            // name / exec basename / StartupWMClass, so a
            // pin saved as "chrome" or "Google Chrome"
            // still resolves instead of silently vanishing.
            let apps = markhor_core::apps::scan();
            let want = norm_identity(id);
            let found = apps.iter().find(|a| a.id == id)
                .or_else(|| apps.iter().find(|a| {
                    norm_identity(&a.id) == want
                        || norm_identity(&a.name) == want
                        || a.exec.first().map(|e| {
                            norm_identity(e.rsplit('/').next().unwrap_or(e)) == want
                        }).unwrap_or(false)
                        || a.startup_wm_class.as_deref()
                            .map(|c| norm_identity(c) == want)
                            .unwrap_or(false)
                }));
            if found.is_none() {
                println!("DOCK_PIN_UNRESOLVED id={}", id);
            }
            found.cloned().map(|a| DockItem {
                    id: a.id.clone(),
                    label: a.name.clone(),
                    icon: a.icon.clone(),
                    categories: a.categories.clone(),
                    exec: Some(a.exec.clone()),
                    entry: Some(a.clone()),
                    action: None,
                    file: None,
                    running_win: None,
                    running: false,
                    separator: false,
                })
        }
    }
}

struct Dock {
    conn: Conn,
    screen: usize,
    root: Window,
    atoms: markhor_x11::Atoms,
    win: Window,
    visual: Visualid,
    colormap: Colormap,
    theme: LiveTheme,
    cfg: DockCfg,
    icons: markhor_render::IconCache,
    cursors: markhor_x11::CursorTheme,
    items: Vec<DockItem>,
    /// Item I1: shared context menu + the dock item it
    /// belongs to, by identity (id, file) — R153.
    menu: markhor_appkit::ContextMenu,
    menu_item: Option<(String, Option<String>)>,
    hits: Vec<(i32, i32, usize)>, // x, width, item index (from last draw)
    pointer_x: i32,               // -1 when outside
    hover: i32,                   // item index or -1
    label_win: Option<Window>,
    /// v0.0.41: retained hover-label scene + shown state for
    /// the reused label window.
    label_scene: markhor_render::scene::Scene,
    label_shown: bool,
    /// v0.1.4 stage 2 tooltip rise (entrance, final x/y).
    label_anim: Option<(markhor_appkit::Entrance, i32, i32)>,
    /// v0.0.19: pending hover label — (item index, hover start).
    /// The label shows only after dock_label_delay_ms of
    /// CONTINUOUS hover on the same icon (macOS-like); moving to
    /// another icon restarts the delay. Magnification stays
    /// immediate. Checked every loop pass in main().
    label_pending: Option<(i32, std::time::Instant)>,
    /// Last _MARKHOR_DOCK_ICON_CENTERS payload published on root, so
    /// draw() (every motion event while magnifying) only writes
    /// the property when the resting geometry actually changes.
    published_centres: String,
    published_rects: String,
    /// Cheap signature of everything publish_icon_centres depends
    /// on, checked before any WM_CLASS round-trips.
    centres_sig: u64,
    /// R83: true while a glide/animation frame is drawn;
    /// strut/centre publishing is resting-geometry work
    /// and is skipped until settle.
    animating_frame: bool,
    geom_log: String,
    drag_resize: Option<(i32, i32)>, // start pointer root y, start icon size
    hidden: bool,
    /// v0.0.31: unmapped because Markpad is open (separate
    /// from the auto-hide `hidden` slide-down state).
    launchpad_hidden: bool,
    /// v0.0.249: unmapped because the lock screen is up.
    lock_hidden: bool,
    lock_check_at: std::time::Instant,
    /// Perf 2026-12-23: last root child list + the subset
    /// carrying _MARKHOR_LOCK. The 300 ms lock check used to
    /// query the property on EVERY root child (~15 X round
    /// trips, the Dock's biggest idle ctxt source); now a
    /// full scan runs only when the child list changes, and
    /// between changes only known candidates' map state is
    /// checked (a lock window's creation changes the list,
    /// so it is always discovered on the next check).
    lock_children: Vec<Window>,
    lock_candidates: Vec<Window>,
    launchpad_atom: Atom,
    /// EWMH window-type atoms beyond markhor-x11's set, with
    /// their suffixes, for the background-window filter.
    type_atoms: Vec<(Atom, &'static str)>,
    role_atom: Atom,
    /// Last stale-property check while launchpad_hidden (a
    /// crashed launcher must not leave the Dock unmapped).
    lp_check_at: std::time::Instant,
    /// (total_w, height, margin, headroom, protruding icon
    /// rects) the INPUT shape was last set for (v0.0.211:
    /// headroom/icon rects included so magnification motion
    /// re-shapes exactly when the geometry moves, and the
    /// Expose that shaping generates re-draws to the same key
    /// — no expose loop).
    shape_key: (i32, i32, i32, i32, i32, Vec<(i32, i32, i32, i32)>),
    /// (total_w, height, margin, headroom, hidden, radius,
    /// protruding icon rects) the BOUNDING shape was last
    /// set for.
    shape_b_key: (i32, i32, i32, i32, i32, bool, i32, Vec<(i32, i32, i32, i32)>),
    /// v0.0.18 (D1): an opaque wallpaper backdrop was painted
    /// into the margin (comp-off or the startup race) and has
    /// not yet been cleared by a comp-on present with the
    /// bounding shape dropped. Clearing on EVERY draw looped:
    /// shape changes generate Expose, Expose redraws, redraw
    /// changed the shape again (markhor-dock at 64% CPU, starving
    /// the Store catalogue load past the daily-driver gate).
    backdrop_stale: bool,
    /// Retained-mode Dock scene (v0.0.36).
    scene: markhor_render::scene::Scene,
    /// v0.1.4 frame-time instrumentation: when
    /// MARKHOR_DOCK_PERF=<file> is set, every draw appends
    /// one line (t_us since start, draw_us, nodes painted,
    /// presented px, bar width, pointer_x, motion/expose
    /// event counters, last motion X timestamp) so Dock
    /// smoothness is measured in-app, never judged from a
    /// capture's frame rate. Buffered; zero cost unset
    /// (one Option check per draw).
    perf_start: std::time::Instant,
    perf_out: Option<std::io::BufWriter<std::fs::File>>,
    perf_lines: u64,
    perf_motion: u64,
    perf_expose: u64,
    perf_motion_xtime: u32,
    /// v0.1.4 animation state. `anim_sizes` = DISPLAYED icon
    /// sizes (float, aligned with items), easing toward the
    /// pointer targets; `slide` 0=shown..1=hidden; `bounce`
    /// = (item id, launch instant); `dirty` = a frame is owed;
    /// `pointer_root_x` keeps targets honest while the bar
    /// re-centres under a still pointer.
    anim_sizes: Vec<f64>,
    /// §3.7 magnification spring velocities, aligned with
    /// anim_sizes.
    anim_vel: Vec<f64>,
    slide: f64,
    bounce: Option<(String, std::time::Instant)>,
    dirty: bool,
    pointer_root_x: i32,
    /// Bar x inside the fixed-size window (v0.1.4), for
    /// event -> bar coordinate conversion.
    bar_bx: i32,
    /// Last configure_window sent (v0.1.4: identical
    /// geometry is not re-sent every animation frame).
    last_configure: (i32, i32, i32, i32, bool),
    last_strut: Option<[u32; 12]>,
    /// 0.1.4: actual window depth. A depth-24 window has no
    /// alpha whatever the compositor does later, so it must
    /// never get a shadow margin (opaque black slab).
    win_depth: u8,
    /// 2026-12-19 scroll flicker: the client list the items
    /// were last rebuilt from. A PropertyNotify whose list
    /// is unchanged (the WM republishing on focus) owes no
    /// rebuild and no frame.
    last_client_list: Vec<Window>,
    /// S4-016: a left press on an icon — (item id, press root
    /// x, dragging). Activation defers to release (macOS), so
    /// a press that moves past the threshold reorders pinned
    /// apps/files live instead of launching.
    press: Option<(String, i32, bool)>,
    /// S4-023: last Trash count + check, so the full/empty
    /// icon follows external trashing without a client change.
    trash_n: usize,
    trash_check_at: std::time::Instant,
    /// R86: trash count on a worker (read_dir of a huge
    /// Trash must not stall the Dock frame).
    trash_rx: Option<std::sync::mpsc::Receiver<usize>>,
    /// S4-017/018 XDND drop target state.
    xdnd: markhor_appkit::xdnd::Atoms,
    xdnd_hover: Option<(Window, u32, Vec<Atom>)>, // source, version, types
    xdnd_pending: Option<(Window, u32, Atom, std::time::Instant)>, // source, version, chosen, deadline
    /// R5 keyboard mode (Ctrl+F3): focused item index while
    /// the Dock holds the keyboard grab; None = pointer mode.
    /// The Dock had NO KeyPress handling at all before.
    kb_focus: Option<usize>,
    kb_prev_focus: Option<Window>,
    kb_type: (String, std::time::Instant),
    keymap: Option<markhor_appkit::Keymap>,
}

/// Rectangles approximating a rounded rect, for X Shape bounding
/// regions (same row-merge construction as markhor-wm's).
fn rounded_rects(x0: i32, y0: i32, w: i32, h: i32, r: i32) -> Vec<x11rb::protocol::xproto::Rectangle> {
    use x11rb::protocol::xproto::Rectangle;
    if w <= 0 || h <= 0 {
        return Vec::new();
    }
    let r = r.max(0).min(w / 2).min(h / 2);
    if r == 0 {
        return vec![Rectangle { x: x0 as i16, y: y0 as i16, width: w as u16, height: h as u16 }];
    }
    let inset = |dy: i32| -> i32 {
        let d = (r - dy) as f64;
        let v = r as f64 - (r as f64 * r as f64 - d * d).max(0.0).sqrt();
        v.ceil() as i32
    };
    let mut out: Vec<Rectangle> = Vec::new();
    let mut y = 0;
    while y < h {
        let mut l = 0;
        let mut rr = 0;
        if y < r {
            l = l.max(inset(y));
            rr = rr.max(inset(y));
        }
        if y >= h - r {
            let dy = y - (h - r);
            l = l.max(inset(r - 1 - dy));
            rr = rr.max(inset(r - 1 - dy));
        }
        let mut y2 = y + 1;
        while y2 < h {
            let (mut l2, mut r2) = (0, 0);
            if y2 < r {
                l2 = l2.max(inset(y2));
                r2 = r2.max(inset(y2));
            }
            if y2 >= h - r {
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
            x: (x0 + l) as i16,
            y: (y0 + y) as i16,
            width: (w - l - rr).max(0) as u16,
            height: (y2 - y) as u16,
        });
        y = y2;
    }
    out
}

/// Batch 5: newest entries of a stack folder, mtime-desc,
/// hidden files skipped, capped.
fn stack_entries(dir: &std::path::Path, limit: usize) -> Vec<std::path::PathBuf> {
    let mut entries: Vec<(std::time::SystemTime, std::path::PathBuf)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let mtime = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
            entries.push((mtime, e.path()));
        }
    }
    entries.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    entries.into_iter().take(limit).map(|(_, p)| p).collect()
}

fn trash_counts() -> (usize, usize) {
    let base = markhor_core::trash_dir();
    let count = |d: &std::path::Path| std::fs::read_dir(d).map(|r| r.count()).unwrap_or(0);
    (count(&base.join("files")), count(&base.join("info")))
}

/// Empty the Trash (same store markhor-files uses); returns the
/// number of entries removed.
fn empty_trash() -> usize {
    let base = markhor_core::trash_dir();
    let mut n = 0;
    for sub in ["files", "info"] {
        if let Ok(entries) = std::fs::read_dir(base.join(sub)) {
            for e in entries.flatten() {
                let p = e.path();
                // R12: symlink_metadata, not is_dir() — a
                // trashed symlink to a directory must lose the
                // link only, never recurse toward its target.
                let is_real_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
                let ok = if is_real_dir { std::fs::remove_dir_all(&p).is_ok() } else { std::fs::remove_file(&p).is_ok() };
                if ok {
                    n += 1;
                }
            }
        }
    }
    n
}

fn item_matches(it: &DockItem, key: &str) -> bool {
    // A running window matches its pinned item by id, label, or the
    // basename of the pinned exec command.  The exec check matters:
    // WM_CLASS is "Xfce4-terminal" for the terminal, which matches
    // neither pinned id "terminal" nor label "Terminal", so every
    // running terminal spawned a duplicate Dock icon (a generic
    // "X" letter tile) and widened/re-centred the Dock, shifting
    // the pinned icons under later clicks (daily-driver step 4:
    // the Firefox-restore click hit Settings instead).
    if it.id.eq_ignore_ascii_case(key) || it.label.eq_ignore_ascii_case(key) {
        return true;
    }
    if let Some(exec) = it.exec.as_ref().and_then(|e| e.first()) {
        let base = exec.rsplit('/').next().unwrap_or(exec.as_str());
        if base.eq_ignore_ascii_case(key) {
            return true;
        }
    }
    false
}

/// 2026-12-28 real-HW defects: background apps (ibus,
/// indicators) shown in the Dock, and a PWA + its browser both
/// carrying running dots. The pure identity/filter/grouping
/// rules below are the fix; rebuild_items feeds them live
/// WM_CLASS / WM_WINDOW_ROLE / _NET_WM_WINDOW_TYPE / state.
///
/// Normalised identity: lowercase alphanumeric tokens split on
/// any separator, reverse-DNS prefixes dropped ("org.mozilla.
/// firefox" -> ["firefox"], "Xfce4-terminal" -> ["xfce4",
/// "terminal"], "chrome-abc-Default" -> ["chrome","abc",
/// "default"]).
fn identity_tokens(s: &str) -> Vec<String> {
    let mut toks: Vec<String> = s
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_ascii_lowercase())
        .collect();
    // Reverse-DNS desktop ids: the app is the last segment
    // (org.mozilla.firefox -> firefox, com.google.Chrome ->
    // chrome); the vendor segments are not identity.
    if toks.len() >= 3
        && matches!(toks[0].as_str(), "org" | "com" | "io" | "net" | "dev" | "app")
    {
        return vec![toks.pop().unwrap()];
    }
    toks
}

fn norm_identity(s: &str) -> String {
    identity_tokens(s).concat()
}

/// Browser family of an identity (WM_CLASS instance/class,
/// desktop id or exec basename), or None. PWAs are windows of
/// their browser: Chromium-family PWAs carry classes like
/// "chrome-<host>-Default" / instance "crx_<appid>", Firefox
/// PWAs "FFPWA-<id>"; grouping them under the browser family
/// is what stops PWA + browser showing two dots/tiles.
#[cfg(test)]
fn browser_family(s: &str) -> Option<&'static str> {
    let toks = identity_tokens(s);
    let joined = toks.concat();
    // Chromium PWA window classes / app ids.
    if joined.starts_with("crx") && joined.len() > 8 {
        return Some("chromium");
    }
    if toks.first().map(|t| t.as_str()) == Some("chrome")
        && toks.iter().any(|t| t == "default" || t == "profile")
    {
        return Some("chromium");
    }
    if joined.starts_with("ffpwa") {
        return Some("firefox");
    }
    for t in &toks {
        match t.as_str() {
            "firefox" | "firefoxesr" | "mozillafirefox" | "librewolf" | "waterfox"
            | "floorp" | "zen" => return Some("firefox"),
            "chromium" | "chromiumbrowser" | "googlechrome" | "chrome" | "brave"
            | "bravebrowser" | "microsoftedge" | "edge" | "vivaldi" | "opera"
            | "operagx" | "arc" | "thorium" | "ungoogledchromium" => {
                return Some("chromium")
            }
            _ => {}
        }
    }
    // Exec basenames that tokenise as one word.
    match joined.as_str() {
        "googlechromestable" | "googlechromeunstable" | "chromiumbrowser"
        | "bravebrowser" | "microsoftedgestable" | "vivaldistable" => Some("chromium"),
        "firefoxesr" | "mozillafirefox" => Some("firefox"),
        _ => None,
    }
}

/// Is this window a PWA/app-mode window of its browser (as
/// opposed to a normal browser window)? Exact pinned-PWA
/// identity still wins in rebuild_items; this only decides
/// family grouping for unpinned windows.
fn is_pwa_identity(s: &str) -> bool {
    let toks = identity_tokens(s);
    let joined = toks.concat();
    (joined.starts_with("crx") && joined.len() > 8)
        || joined.starts_with("ffpwa")
        // R103: Chromium-family PWA classes are
        // "<browser>-<appid>-Default" for every vendor
        // (brave-…, msedge-…, vivaldi-…), not only chrome-…;
        // the chrome-only check grouped a Brave/Edge PWA
        // under its browser tile again.
        || (toks.len() >= 3
            && matches!(toks.first().map(|t| t.as_str()),
                Some("chrome" | "chromium" | "brave" | "msedge" | "edge"
                    | "vivaldi" | "opera" | "arc" | "thorium" | "ungoogled"))
            && toks.iter().any(|t| t == "default" || t == "profile"))
}

/// Background / indicator-only identity denylist: input
/// methods, tray/indicator applets, panels, docks, desktops,
/// notification daemons, portals and session plumbing. Token
/// match (not raw substring) so "indicator" hides
/// indicator-sound but a real app named e.g. "Dockside" or
/// "Panela" survives; a small prefix list covers the daemon
/// families whose names are glued (ibus-*, xfce4-panel...).
fn is_background_identity(s: &str) -> bool {
    let toks = identity_tokens(s);
    if toks.is_empty() {
        return false;
    }
    const TOKENS: &[&str] = &[
        "ibus", "fcitx", "fcitx5", "indicator", "ayatana", "appindicator",
        "tray", "systray", "statusicon", "applet", "panel", "dock",
        "notification", "notifications", "notifyd", "osd",
        "splash", "conky", "polybar", "tint2", "plank", "latte",
        "dunst", "mako", "swaync", "waybar", "eww", "ags", "gbar",
        "gvfs", "udiskie", "blueman", "pasystray", "caffeine",
        "redshift", "gammastep", "polkit", "atspi", "dbus", "wireplumber",
        "pipewire", "pulseaudio", "networkmanager", "kdeconnect",
        "solaar", "openrgb",
    ];
    if toks.iter().any(|t| TOKENS.contains(&t.as_str())) {
        return true;
    }
    let joined = toks.concat();
    const PREFIXES: &[&str] = &[
        "ibus", "fcitx", "indicator", "ayatana", "xfce4panel", "xfdesktop",
        "gnomeshell", "cinnamonshell", "plasmashell", "matepanel",
        "lxpanel", "lxqtpanel", "budgiepanel", "wingpanel", "xfce4notifyd",
        "notificationdaemon", "xdgdesktopportal", "gnomekeyring",
        "kwallet", "seahorseagent", "gcrprompter", "pinentry",
        "markhorpanel", "markhordock", "markhornotify", "markhorlock",
        "markhorsaver", "markhorportal", "markhorsecrets",
        "markhorpolkitagent", "markhorlauncher",
        "markhorsearch", "markhorwidgets", "markhorclipboard",
        "markhorgreeter",
    ];
    PREFIXES.iter().any(|p| joined.starts_with(p))
}

/// Window types that never make a Dock tile, by EWMH suffix.
fn is_background_window_type(type_suffix: &str) -> bool {
    matches!(
        type_suffix,
        "DOCK" | "DESKTOP" | "NOTIFICATION" | "SPLASH" | "TOOLBAR" | "MENU"
            | "DROPDOWN_MENU" | "POPUP_MENU" | "TOOLTIP" | "COMBO" | "DND"
    )
}

/// The whole Dock-tile filter, pure. `types` are EWMH type
/// suffixes ("NORMAL", "DIALOG", "UTILITY", ...); `role` is
/// WM_WINDOW_ROLE; `nodisplay` = the window's identity matches
/// only a NoDisplay/Hidden .desktop entry (or a known
/// background exec) and no visible app entry.
#[allow(clippy::too_many_arguments)]
fn dock_window_hidden(
    instance: &str,
    class: &str,
    role: &str,
    types: &[&str],
    skip_taskbar: bool,
    transient: bool,
    has_normal_same_identity: bool,
    nodisplay: bool,
) -> bool {
    if skip_taskbar {
        return true;
    }
    if types.iter().any(|t| is_background_window_type(t)) {
        return true;
    }
    // Utility/dialog TRANSIENTS are sheets of another window,
    // never their own tile. A dialog-only foreign app (no
    // transient parent, no normal window) still shows.
    if transient && types.iter().any(|t| matches!(*t, "UTILITY" | "DIALOG")) {
        return true;
    }
    if types.iter().any(|t| *t == "DIALOG") && has_normal_same_identity {
        return true;
    }
    if is_background_identity(instance)
        || is_background_identity(class)
        || is_background_identity(role)
    {
        return true;
    }
    // Role values that declare a shell surface outright.
    let role_norm = norm_identity(role);
    if matches!(
        role_norm.as_str(),
        "tray" | "desktop" | "dock" | "panel" | "notification" | "splash"
            | "indicator" | "applet" | "statusicon" | "utility" | "popup"
    ) {
        return true;
    }
    nodisplay
}

/// Group key for running-window dedupe. r100fix1 (owner:
/// Chrome + Claude PWA grouped under one Dock icon): a PWA
/// is its OWN Dock entry, separate from its browser — the
/// 2026-12-28 browser-family grouping is reversed. Exact
/// identity only: PWA windows group by their crx_/app-id
/// identity, browser windows by theirs, everything else by
/// normalised class (instance fallback).
fn running_group_key(instance: &str, class: &str) -> String {
    for cand in [instance, class] {
        if is_pwa_identity(cand) {
            return format!("pwa:{}", norm_identity(cand));
        }
    }
    let key = if !class.is_empty() { class } else { instance };
    format!("app:{}", norm_identity(key))
}

/// Is this Dock item itself a PWA entry (pinned PWA desktop
/// id / StartupWMClass), as opposed to the browser?
fn item_is_pwa(it: &DockItem) -> bool {
    is_pwa_identity(&it.id)
        || it.entry.as_ref().map(|e| {
            is_pwa_identity(&e.id)
                || e.startup_wm_class.as_deref()
                    .map(is_pwa_identity).unwrap_or(false)
        }).unwrap_or(false)
}

/// Exact window<->item identity: class or instance against
/// id, label, exec basename, desktop-entry id and
/// StartupWMClass, all normalised. This is the match a
/// pinned PWA (chrome-<id>-Default) makes; family grouping
/// is only the fallback when no exact item exists.
fn item_matches_window(it: &DockItem, instance: &str, class: &str) -> bool {
    // r100fix1: PWA and browser never match each other's
    // tile. A pinned PWA's exec basename is the browser
    // binary (google-chrome), which item_matches would
    // otherwise light for every Chrome window, and vice
    // versa a PWA window must not light the Chrome pin.
    let win_pwa = is_pwa_identity(class) || is_pwa_identity(instance);
    if win_pwa != item_is_pwa(it) {
        return false;
    }
    if item_matches(it, class) || item_matches(it, instance) {
        return true;
    }
    let keys = [norm_identity(class), norm_identity(instance)];
    let mut cands = vec![norm_identity(&it.id), norm_identity(&it.label)];
    if let Some(exec) = it.exec.as_ref().and_then(|e| e.first()) {
        cands.push(norm_identity(exec.rsplit('/').next().unwrap_or(exec)));
    }
    if let Some(entry) = &it.entry {
        cands.push(norm_identity(&entry.id));
        if let Some(wm) = &entry.startup_wm_class {
            cands.push(norm_identity(wm));
        }
    }
    cands.iter().any(|c| !c.is_empty() && keys.contains(c))
}


/// Visible .desktop entry for a window identity:
/// StartupWMClass first, then id / exec basename, normalised
/// (org.mozilla.firefox window class Firefox, PWA desktop id
/// == PWA window class, xfce4-terminal, ...).
fn app_is_pwa(app: &markhor_core::apps::AppEntry) -> bool {
    is_pwa_identity(&app.id)
        || app.startup_wm_class.as_deref()
            .map(is_pwa_identity).unwrap_or(false)
}

fn app_matches_identity(
    app: &markhor_core::apps::AppEntry,
    instance: &str,
    class: &str,
) -> bool {
    // R176: same PWA/browser kind guard as item_matches_window.
    // A PWA entry's exec basename IS the browser binary, so an
    // unpinned Chrome window matched the first-scanned PWA entry
    // (Claude name/icon/exec on the Chrome running tile), and a
    // PWA window could take the browser entry. Kind must match.
    let win_pwa = is_pwa_identity(class) || is_pwa_identity(instance);
    if win_pwa != app_is_pwa(app) {
        return false;
    }
    let keys = [norm_identity(class), norm_identity(instance)];
    let mut cands = vec![norm_identity(&app.id)];
    if let Some(wm) = &app.startup_wm_class {
        cands.push(norm_identity(wm));
    }
    if let Some(exec) = app.exec.first() {
        cands.push(norm_identity(exec.rsplit('/').next().unwrap_or(exec)));
    }
    cands.iter().any(|c| !c.is_empty() && keys.contains(c))
}

/// Bar-coordinate transform (owner items 26/28). All dock
/// layout stays in bar space: u along the bar, v across it
/// measured from the centre-facing card edge (v=0) to the
/// screen-edge side (v=thickness, where the running dot
/// sits). map_rect_f turns a bar rect into window coords
/// for the configured edge; icons are drawn upright at the
/// mapped rect (never mirrored).
fn map_rect_f(pos: &str, mg: f64, head: f64, along_off: f64, thick: f64,
              u: f64, v: f64, w: f64, h: f64) -> (f64, f64, f64, f64) {
    match pos {
        "top" => (along_off + u, mg + thick - v - h, w, h),
        "left" => (mg + thick - v - h, along_off + u, h, w),
        "right" => (mg + head + v, along_off + u, h, w),
        _ => (along_off + u, mg + head + v, w, h), // bottom
    }
}
fn map_rect(pos: &str, mg: i32, head: i32, along_off: i32, thick: i32,
            u: i32, v: i32, w: i32, h: i32) -> (i32, i32, i32, i32) {
    let (x, y, w, h) = map_rect_f(pos, mg as f64, head as f64, along_off as f64,
        thick as f64, u as f64, v as f64, w as f64, h as f64);
    (x as i32, y as i32, w as i32, h as i32)
}

impl Dock {
    fn pos(&self) -> &str { &self.cfg.position }
    fn vertical(&self) -> bool { matches!(self.cfg.position.as_str(), "left" | "right") }

    /// Shadow margin for this window: live comp margin only
    /// when the window itself can carry alpha (depth 32).
    /// Defence in depth behind the session/WM stale-decision
    /// clear — any race that still lands a depth-24 Dock in a
    /// comp-on session renders the clean shaped opaque card,
    /// never a black halo.
    fn margin(&self) -> i32 {
        if self.win_depth == 32 {
            markhor_render::popup_margin_live(&self.theme.metrics, markhor_x11::comp_off(&self.conn, self.root))
        } else {
            0
        }
    }

    fn base_icon(&self) -> i32 {
        let m = &self.theme.metrics;
        let configured = self.cfg
            .icon_size
            .unwrap_or(m.dock_icon_size)
            .clamp(m.dock_min_icon, m.dock_max_icon);
        // S4-025/026: shrink to fit the screen when many icons
        // / a small resolution would overflow (configured size
        // in dock.toml is untouched; removing pins or a bigger
        // screen restores it). Screen size is 200 ms-cached in
        // markhor-x11, so this is cheap per draw.
        if self.items.is_empty() {
            return configured;
        }
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let along = if self.vertical() { sh } else { sw } as i32;
        let seps = self.items.iter().filter(|i| i.separator).count();
        let reserve = if self.cfg.magnification { (m.dock_magnification * 0.25).clamp(0.0, 0.2) } else { 0.0 };
        fitted_icon_size(configured, self.items.len() - seps, seps,
            dock_end_padding(m.dock_padding, self.cfg.magnification), m.dock_gap, along - 16, reserve)
    }

    fn rebuild_items(&mut self) {
        let mut items: Vec<DockItem> = Vec::new();
        for id in &self.cfg.pinned {
            if let Some(mut it) = pin_spec(id) {
                items.push({
                    it.running = false;
                    it
                });
            }
        }
        // Running apps from the EWMH client list.
        let clients = markhor_x11::get_cardinals(&self.conn, self.root, self.atoms.net_client_list);
        self.last_client_list = clients.clone();
        let apps = markhor_core::apps::scan();
        let hidden_ids: Vec<String> = markhor_core::apps::hidden_identities()
            .iter().map(|i| norm_identity(i)).collect();
        // S16-014 + 2026-12-28: SKIP_TASKBAR / background /
        // indicator-only windows never make a tile, and a
        // dialog only counts when its identity has no normal
        // window (a foreign dialog-only app still shows; a
        // portal sheet does not invent a tile).
        struct WinInfo {
            w: Window,
            instance: String,
            class: String,
            types: Vec<&'static str>,
            role: String,
            skip_taskbar: bool,
            transient: bool,
        }
        let wins: Vec<WinInfo> = clients.iter().map(|&w| {
            let (instance, class) = markhor_x11::window_class(&self.conn, w);
            let type_atoms = markhor_x11::get_cardinals(
                &self.conn, w, self.atoms.net_wm_window_type);
            let types: Vec<&'static str> = self.type_atoms.iter()
                .filter(|(a, _)| type_atoms.contains(a))
                .map(|(_, suffix)| *suffix).collect();
            let states = markhor_x11::get_cardinals(&self.conn, w, self.atoms.net_wm_state);
            let skip_taskbar = states.contains(&self.atoms.net_wm_state_skip_taskbar);
            let role = if self.role_atom != 0 {
                self.conn.get_property(false, w, self.role_atom, AtomEnum::ANY, 0, 64)
                    .ok().and_then(|c| c.reply().ok())
                    .map(|r| String::from_utf8_lossy(&r.value).trim_end_matches('\0').to_string())
                    .unwrap_or_default()
            } else { String::new() };
            let transient = markhor_x11::get_cardinals(
                &self.conn, w, self.atoms.wm_transient_for)
                .first().map(|t| *t != 0 && *t != w && *t != self.root).unwrap_or(false);
            WinInfo { w, instance, class, types, role, skip_taskbar, transient }
        }).collect();
        let normal_groups: Vec<String> = wins.iter()
            .filter(|wi| !wi.types.contains(&"DIALOG") && !wi.types.contains(&"UTILITY"))
            .map(|wi| running_group_key(&wi.instance, &wi.class))
            .collect();
        let mut seen_groups: Vec<String> = Vec::new();
        for wi in &wins {
            let (w, instance, class) = (wi.w, &wi.instance, &wi.class);
            let key = if !class.is_empty() { class.clone() } else { instance.clone() };
            if key.is_empty() {
                continue;
            }
            // Exact pinned identity wins over every heuristic
            // below except shell-surface window types: a pin
            // the user placed is a tile they asked for.
            let pinned_exact = items.iter().position(|i| {
                !i.separator && item_matches_window(i, instance, class)
            });
            let shell_type = wi.types.iter().any(|t| is_background_window_type(t));
            if shell_type {
                continue;
            }
            let group = running_group_key(instance, class);
            if pinned_exact.is_none() {
                let visible_app = apps.iter().any(|a| {
                    app_matches_identity(a, instance, class)
                });
                let nodisplay = !visible_app && [instance.as_str(), class.as_str()]
                    .iter().any(|id| hidden_ids.contains(&norm_identity(id)));
                if dock_window_hidden(
                    instance, class, &wi.role, &wi.types, wi.skip_taskbar,
                    wi.transient, normal_groups.contains(&group), nodisplay,
                ) {
                    continue;
                }
            } else if wi.skip_taskbar {
                continue;
            }
            if let Some(idx) = pinned_exact {
                items[idx].running = true;
                // Exact-identity window is the click target.
                if items[idx].running_win.is_none()
                    || !(is_pwa_identity(class) || is_pwa_identity(instance))
                {
                    items[idx].running_win = Some(w);
                }
                seen_groups.push(running_group_key(instance, class));
                continue;
            }
            if seen_groups.contains(&group) {
                continue;
            }
            seen_groups.push(group);
            if self.cfg.show_running {
                let app = apps.iter().find(|a| app_matches_identity(a, instance, class));
                items.push(DockItem {
                    id: key.clone(),
                    label: app.map(|a| a.name.clone())
                        .unwrap_or_else(|| markhor_core::apps::prettify_class(&key)),
                    icon: app.map(|a| a.icon.clone()).unwrap_or_else(|| key.to_lowercase()),
                    categories: app.map(|a| a.categories.clone()).unwrap_or_default(),
                    exec: app.map(|a| a.exec.clone()),
                    entry: app.cloned(),
                    action: None,
                    file: None,
                    running_win: Some(w),
                    running: true,
                    separator: false,
                });
            }
        }
        // Recent apps (v0.0.9): up to 3, most recent first, that
        // are not already pinned or running here — macOS's Dock
        // recents section, behind the show_recents token.
        if self.cfg.show_recents {
            let mut recents: Vec<DockItem> = Vec::new();
            for app in markhor_core::apps::recents() {
                // v0.0.53: dedupe by identity, not id alone —
                // pinned ids are short ("files"/"terminal"/
                // "settings") while recents carry desktop ids
                // ("markhor-files"/…), so Files appeared twice: pinned
                // with its running dot plus a recent copy (owner
                // screenshot). Match id, label, or exec basename,
                // the same identity rule as running windows.
                let app_exec = app.exec.first().map(|e| e.rsplit('/').next().unwrap_or(e).to_string()).unwrap_or_default();
                // r100fix1: a PWA recent (exec = browser binary)
                // is not a duplicate of the pinned browser, and
                // a browser recent is not a duplicate of a
                // pinned PWA — exec-basename dedupe only within
                // the same PWA/browser kind.
                let app_pwa = app_is_pwa(&app);
                let dup = items.iter().chain(recents.iter()).any(|i| {
                    i.id == app.id
                        || item_matches(i, &app.id)
                        || (app_pwa == item_is_pwa(i)
                            && (item_matches(i, &app.name)
                                || (!app_exec.is_empty()
                                    && item_matches(i, &app_exec))))
                });
                if dup {
                    continue;
                }
                recents.push(DockItem {
                    id: app.id.clone(),
                    label: app.name.clone(),
                    icon: app.icon.clone(),
                    categories: app.categories.clone(),
                    exec: Some(app.exec.clone()),
                    entry: Some(app.clone()),
                    action: None,
                    file: None,
                    running_win: None,
                    running: false,
                    separator: false,
                });
                if recents.len() >= 3 {
                    break;
                }
            }
            if !recents.is_empty() {
                items.push(DockItem {
                    id: "sep-recents".into(),
                    label: String::new(),
                    icon: String::new(),
                    categories: String::new(),
                    exec: None,
                    entry: None,
                    action: None,
                    file: None,
                    running_win: None,
                    running: false,
                    separator: true,
                });
                items.extend(recents);
            }
        }
        items.push(DockItem {
            id: "sep".into(),
            label: String::new(),
            icon: String::new(),
            categories: String::new(),
            exec: None,
            entry: None,
            action: None,
            file: None,
            running_win: None,
            running: false,
            separator: true,
        });
        // Item P5b: pinned files sit right of the separator,
        // before the Trash (the macOS Dock layout).
        for path in &self.cfg.files {
            let p = std::path::Path::new(path);
            if !p.exists() {
                continue;
            }
            let label = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.clone());
            let icon = if p.is_dir() { "folder" } else { "text-x-generic" };
            items.push(DockItem {
                id: format!("file:{}", path),
                label,
                icon: icon.into(),
                categories: String::new(),
                exec: None,
                entry: None,
                action: None,
                file: Some(path.clone()),
                running_win: None,
                running: false,
                separator: false,
            });
        }
        // Batch 5: Downloads stack (macOS Dock stack): click
        // opens a popup of the newest downloads. Only when
        // the folder exists and show_stack is on.
        if self.cfg.show_stack {
            let downloads = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("Downloads");
            if downloads.is_dir() {
                items.push(DockItem {
                    id: "stack-downloads".into(),
                    label: "Downloads".into(),
                    icon: "folder-download".into(),
                    categories: String::new(),
                    exec: None,
                    entry: None,
                    action: Some("stack".into()),
                    file: None,
                    running_win: None,
                    running: false,
                    separator: false,
                });
            }
        }
        items.push(DockItem {
            id: "trash".into(),
            label: "Trash".into(),
            // v0.0.16: the vendored user-trash glyph is near-white
            // (drawn for a dark Dock) and vanished on the light
            // Dock card; both themes ship a dark-bodied variant
            // for light surfaces. Theme poll rebuilds items, so
            // this follows appearance live.
            // S4-023: full/empty state — both vendored themes
            // ship user-trash-full(-dark); the count was only
            // gating the menu before, so full and empty were
            // pixel-identical.
            icon: match (self.theme.theme.mode == "light", trash_counts().0 > 0) {
                (true, true) => "user-trash-full-dark".into(),
                (true, false) => "user-trash-dark".into(),
                (false, true) => "user-trash-full".into(),
                (false, false) => "user-trash".into(),
            },
            categories: String::new(),
            exec: Some(vec!["markhor-files".into(), "--trash".into()]),
            entry: None,
            action: Some("trash".into()),
            file: None,
            running_win: None,
            running: false,
            separator: false,
        });
        // v0.1.4: displayed sizes survive a rebuild by item
        // id (a running-dot flip must not snap magnification).
        let old = std::mem::replace(&mut self.items, items);
        let old_sizes = self.anim_sizes.clone();
        // S4-025: fitted size of the NEW item list (base_icon
        // before the swap described the old list, so 22 pins at
        // 64 px seeded 64 px anim sizes and, with no frame owed,
        // the bar stayed overflowed — live-caught). Clamp kept
        // sizes to the fitted base (+ magnification room) and
        // owe a frame so any remainder eases.
        let base = self.base_icon() as f64;
        let cap = if self.cfg.magnification {
            base * (1.0 + self.theme.metrics.dock_magnification)
        } else { base };
        self.anim_sizes = self.items.iter().map(|it| {
            old.iter().position(|o| o.id == it.id)
                .and_then(|i| old_sizes.get(i).copied())
                .unwrap_or(base).clamp(8.0, cap.max(8.0))
        }).collect();
        self.anim_vel = vec![0.0; self.items.len()];
        self.dirty = true;
        println!("DOCK_ITEMS n={} base={}", self.items.len(), self.base_icon());
    }

    /// v0.0.28 reduced-effects profile (auto = comp-off/RDP).
    fn reduced(&self) -> bool {
        self.theme.metrics.reduced_performance(markhor_x11::comp_off(&self.conn, self.root))
    }

    /// Window headroom above the card right now (v0.0.211).
    /// Hidden state keeps its exact pre-existing geometry
    /// (4 px reveal strip), so headroom is 0 while hidden
    /// and the window grows upward on unhide.
    fn headroom(&self) -> i32 {
        if self.hidden && self.slide >= 0.999 {
            return 0;
        }
        let m = &self.theme.metrics;
        let mag = dock_headroom(self.base_icon(), self.cfg.magnification, m.dock_magnification, m.spacing_sm);
        // v0.1.4: a bouncing icon needs the same sky even
        // with magnification off (amplitude + spacing).
        let bounce = if m.dock_bounce && m.animations_on() {
            (self.base_icon() as f64 * 0.5 * m.effective_intensity()).ceil() as i32 + m.spacing_sm.max(0)
        } else { 0 };
        mag.max(bounce)
    }

    /// Displayed size of item i (rounded slot px).
    fn display_size(&self, i: usize) -> i32 {
        self.anim_sizes.get(i).map(|v| v.round() as i32)
            .unwrap_or_else(|| self.base_icon())
            .max(8)
    }

    /// Current launch-bounce lift for an item (0 = none).
    fn bounce_offset(&self, item: &DockItem) -> i32 {
        let m = &self.theme.metrics;
        match &self.bounce {
            Some((id, at)) if *id == item.id && m.dock_bounce && m.animations_on() => {
                bounce_lift(at.elapsed().as_secs_f64() * 1000.0,
                    m.scaled_ms(m.dock_bounce_ms), self.base_icon(),
                    m.effective_intensity()).round() as i32
            }
            _ => 0,
        }
    }

    /// v0.1.4: advance magnification/slide/bounce by dt.
    /// True while anything is still moving (the loop paces
    /// frames then, and sleeps settled otherwise — zero idle
    /// animation CPU). All amounts/durations are the shared
    /// tokens: MotionKind::Dock settle, dock_autohide_
    /// animation_ms slide, dock_bounce_ms period,
    /// animation_intensity bounce amplitude; motion off or
    /// Reduce Motion snaps everything in one step.
    fn step_animation(&mut self, dt_ms: f64) -> bool {
        let m = self.theme.metrics.clone();
        let mut moving = false;
        // Magnification targets in RESTING bar coordinates:
        // the pointer's root x against the resting origin, so
        // the bar widening/re-centring under a still pointer
        // cannot feed back into the targets.
        let base = self.base_icon();
        let widths: Vec<i32> = self.items.iter()
            .map(|i| if i.separator { SEP_SLOT_W } else { base }).collect();
        let (resting_w, slots) = dock_geometry(dock_end_padding(m.dock_padding, self.cfg.magnification), m.dock_gap, &widths);
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let along_screen = if self.vertical() { sh } else { sw } as i32;
        let pointer_rest = if self.pointer_root_x >= 0 {
            Some((self.pointer_root_x - (along_screen - resting_w) / 2) as f64)
        } else if self.pointer_x >= 0 { Some(self.pointer_x as f64) } else { None };
        if self.anim_sizes.len() != self.items.len() {
            self.anim_sizes = vec![base as f64; self.items.len()];
        }
        if self.anim_vel.len() != self.items.len() {
            self.anim_vel = vec![0.0; self.items.len()];
        }
        let snap = !m.animations_on();
        for i in 0..self.items.len() {
            let target = if self.items[i].separator {
                base as f64
            } else if self.cfg.magnification && !self.hidden {
                match pointer_rest {
                    Some(px) => {
                        let (cx, w) = slots[i];
                        magnification_target(base, m.dock_magnification, px, (cx + w / 2) as f64)
                    }
                    None => base as f64,
                }
            } else { base as f64 };
            // §3.7 spring (170/22); Reduce Motion snaps.
            let (v, vel, settled) = if snap {
                (target, 0.0, true)
            } else {
                // R52: magnification speed token scales spring time.
                spring_step(self.anim_sizes[i], self.anim_vel[i], target,
                    dt_ms * m.dock_magnification_speed.clamp(0.25, 3.0))
            };
            // R52 containment: spring overshoot must never
            // exceed the headroom the window reserved —
            // that overshoot was the clipped icon top.
            let max_sz = base as f64 * (1.0 + m.dock_magnification.clamp(0.0, 0.6));
            let (v, vel) = if v > max_sz { (max_sz, vel.min(0.0)) } else { (v, vel) };
            self.anim_sizes[i] = v;
            self.anim_vel[i] = vel;
            moving |= !settled;
        }
        // Auto-hide / fullscreen slide (was an instant jump).
        let slide_target = if self.hidden { 1.0 } else { 0.0 };
        let salpha = markhor_theme::smoothing_alpha(dt_ms, m.scaled_ms(m.dock_autohide_animation_ms));
        let (v, settled) = approach(self.slide, slide_target, salpha, 0.002);
        self.slide = v;
        moving |= !settled;
        // Bounce ends when the app is running (after a
        // two-period minimum so a fast launch still
        // visibly jumps), or capped (6 periods / 5 s: a
        // failed launch must not bounce forever).
        if let Some((id, at)) = &self.bounce {
            let running = self.items.iter().any(|i| &i.id == id && i.running);
            // Launching state survives animations-off: the
            // indicator dot is the feedback then.
            if bounce_should_end(at.elapsed().as_millis() as u64,
                                 m.scaled_ms(m.dock_bounce_ms), running) {
                self.bounce = None;
                self.dirty = true;
            } else {
                moving = true;
            }
        }
        // v0.1.4 stage 2 tooltip rise, same paced loop.
        if let Some((e, fx, fy)) = self.label_anim.clone() {
            e.note_frame();
            if let Some(win) = self.label_win {
                markhor_appkit::slide_window(&self.conn, win, fx,
                    fy + e.offset(&m).round() as i32);
            }
            if e.active() { moving = true; } else { self.label_anim = None; }
        }
        moving
    }

    /// Flip the auto-hide state, logging the reason
    /// (v0.0.211: DOCK_AUTOHIDE state changes carry why, so
    /// an RDP session log shows reveal-zone vs band-clear
    /// vs pointer-away instead of a silent disappearance).
    fn set_hidden(&mut self, hidden: bool, reason: &str) {
        if self.hidden == hidden {
            return;
        }
        self.hidden = hidden;
        self.dirty = true; // v0.1.4: the loop slides it
        println!("DOCK_AUTOHIDE hidden={} reason={}", hidden, reason);
        markhor_core::log("markhor-dock", &format!("DOCK_AUTOHIDE hidden={} reason={}", hidden, reason));
        self.draw();
    }

    /// v0.0.211: does any viewable client window intersect
    /// the Dock band (bottom strip across the Dock's
    /// x-range, dock height + bottom margin tall)? The
    /// Dock/label, shell ABOVE windows and the desktop are
    /// excluded. Geometry is translated to root coords
    /// (client windows sit inside WM frames, so get_geometry
    /// alone is frame-relative).
    fn dock_band_occupied(&self) -> bool {
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let m = &self.theme.metrics;
        let (total_w, height, _) = self.layout();
        let band = match self.pos() {
            "top" => ((sw as i32 - total_w) / 2, 0, total_w, height + m.dock_bottom_margin),
            "left" => (0, (sh as i32 - total_w) / 2, height + m.dock_bottom_margin, total_w),
            "right" => (sw as i32 - height - m.dock_bottom_margin,
                        (sh as i32 - total_w) / 2, height + m.dock_bottom_margin, total_w),
            _ => ((sw as i32 - total_w) / 2,
                  sh as i32 - height - m.dock_bottom_margin,
                  total_w, height + m.dock_bottom_margin),
        };
        let current_desktop = markhor_x11::get_cardinals(&self.conn, self.root, self.atoms.net_current_desktop)
            .first()
            .copied();
        let mut clients = markhor_x11::get_cardinals(&self.conn, self.root, self.atoms.net_client_list);
        if clients.is_empty() {
            // No EWMH list (no WM / not yet published): fall
            // back to root children; the exclusions below
            // filter shell/desktop/frames-with-ABOVE out.
            if let Ok(tree) = self.conn.query_tree(self.root) {
                if let Ok(reply) = tree.reply() {
                    clients = reply.children;
                }
            }
        }
        let mut rects: Vec<(i32, i32, i32, i32, bool, bool)> = Vec::new();
        for w in clients {
            if w == self.win || Some(w) == self.label_win || w == self.root {
                continue;
            }
            let viewable = self
                .conn
                .get_window_attributes(w)
                .ok()
                .and_then(|c| c.reply().ok())
                .map(|a| a.map_state == MapState::VIEWABLE)
                .unwrap_or(false);
            if !viewable {
                continue;
            }
            let types = markhor_x11::get_cardinals(&self.conn, w, self.atoms.net_wm_window_type);
            if types.iter().any(|t| {
                *t == self.atoms.net_wm_window_type_desktop
                    || *t == self.atoms.net_wm_window_type_dock
            }) {
                continue;
            }
            let states = markhor_x11::get_cardinals(&self.conn, w, self.atoms.net_wm_state);
            if states.iter().any(|s| {
                *s == self.atoms.net_wm_state_above || *s == self.atoms.net_wm_state_hidden
            }) {
                continue;
            }
            if let Some(cur) = current_desktop {
                if let Some(d) = markhor_x11::get_cardinals(&self.conn, w, self.atoms.net_wm_desktop)
                    .first()
                    .copied()
                {
                    // 0xFFFF_FFFF = on all desktops.
                    if d != cur && d != 0xFFFF_FFFF {
                        continue;
                    }
                }
            }
            let Some(geo) = markhor_x11::geometry(&self.conn, w) else { continue };
            let Ok(trans) = self.conn.translate_coordinates(w, self.root, 0, 0) else { continue };
            let Ok(t) = trans.reply() else { continue };
            let border = geo.border_width as i32;
            rects.push((
                t.dst_x as i32 - border,
                t.dst_y as i32 - border,
                geo.width as i32 + 2 * border,
                geo.height as i32 + 2 * border,
                true,
                false,
            ));
        }
        band_occupied(band, &rects)
    }

    /// v0.0.225: is a viewable client on the current
    /// desktop in _NET_WM_STATE_FULLSCREEN? The Dock then
    /// hides (macOS) instead of restacking itself above
    /// the fullscreen app forever (the v0.0.180 restack
    /// made it permanently over fullscreen content; the
    /// reveal path keeps that responsiveness on hover).
    fn fullscreen_active(&self) -> bool {
        let current_desktop = markhor_x11::get_cardinals(&self.conn, self.root, self.atoms.net_current_desktop)
            .first().copied();
        for w in markhor_x11::get_cardinals(&self.conn, self.root, self.atoms.net_client_list) {
            if w == self.win {
                continue;
            }
            let states = markhor_x11::get_cardinals(&self.conn, w, self.atoms.net_wm_state);
            if !states.iter().any(|st| *st == self.atoms.net_wm_state_fullscreen)
                || states.iter().any(|st| *st == self.atoms.net_wm_state_hidden)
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
            if let Some(cur) = current_desktop {
                if let Some(d) = markhor_x11::get_cardinals(&self.conn, w, self.atoms.net_wm_desktop)
                    .first().copied()
                {
                    if d != cur && d != 0xFFFF_FFFF {
                        continue;
                    }
                }
            }
            return true;
        }
        false
    }

    fn item_size(&self, idx: usize, _widths: &[i32]) -> i32 {
        // v0.1.4: the DISPLAYED (interpolated) size. Targets
        // live in step_animation; layout/draw never recompute
        // magnification from the pointer (that was the instant
        // integer step, and dock_geometry per item per draw).
        self.display_size(idx)
    }

    fn layout(&self) -> (i32, i32, Vec<i32>) {
        // Returns (total width, height, per-item widths at base size).
        let m = &self.theme.metrics;
        let base = self.base_icon();
        let widths: Vec<i32> = self
            .items
            .iter()
            .map(|i| if i.separator { SEP_SLOT_W } else { base })
            .collect();
        // Magnified widths for layout stability: current sizes.
        let sizes: Vec<i32> = self
            .items
            .iter()
            .enumerate()
            .map(|(i, it)| if it.separator { SEP_SLOT_W } else { self.item_size(i, &widths) })
            .collect();
        let (total, _) = dock_geometry(dock_end_padding(m.dock_padding, self.cfg.magnification), m.dock_gap, &sizes);
        let height = dock_height(base, m.dock_padding, m.dock_dot_row_height);
        (total, height, widths)
    }

    /// The current wallpaper file (effective spec,
    /// wallpapers.toml v2) — for the item-I5 comp-off
    /// backdrop.
    fn wallpaper_file(&self, t: &markhor_theme::Theme) -> Option<std::path::PathBuf> {
        markhor_theme::desktop_wallpaper_path(t)
    }

    fn draw(&mut self) {
        // v0.0.31: while Markpad is open the Dock window is
        // unmapped; draw() must not restack it ABOVE the veil
        // (that restack is exactly how it showed through).
        if self.launchpad_hidden {
            return;
        }
        let perf_t0 = std::time::Instant::now();
        // R28: Dock lives on the primary monitor (was
        // centred across the bezel on two monitors).
        let mon = markhor_x11::primary_monitor(&self.conn, self.screen);
        let (sw, sh) = (mon.w, mon.h);
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (total_w, height, widths) = self.layout();
        // Item K1: window = bar + popup margin; (x, y) below are
        // the BAR's screen position, the window sits one margin
        // up-left so the bar lands unchanged and its shadow
        // renders in full (incl. while magnified).
        // v0.0.53: Dock was the only surface keeping the full
        // shadow margin comp-off, painting a wallpaper backdrop
        // slab over windows beneath (owner screenshot). Live
        // margin like every other popup: comp-off mg == 0,
        // shaped opaque card, no shadow/backdrop.
        let mg = self.margin();
        // v0.0.211 magnification headroom: the window grows
        // UPWARD by `head` when magnification is enabled so a
        // magnified icon fits above the card in full; the
        // card's screen position is unchanged (bar coords
        // shift down by head inside the window). Hidden
        // geometry is untouched (head == 0 while hidden).
        let head = self.headroom();
        let base_icon = self.base_icon();
        let sizes: Vec<i32> = self
            .items
            .iter()
            .enumerate()
            .map(|(i, it)| if it.separator { SEP_SLOT_W } else { self.item_size(i, &widths) })
            .collect();
        let (_, slots) = dock_geometry(dock_end_padding(m.dock_padding, self.cfg.magnification), m.dock_gap, &sizes);
        self.hits.clear();
        for (i, &(cx, slot_w)) in slots.iter().enumerate() {
            self.hits.push((cx, slot_w, i));
        }
        // Bar-relative rects of icons protruding above the
        // card; unioned into INPUT + BOUNDING below.
        let separators: Vec<bool> = self.items.iter().map(|i| i.separator).collect();
        let mut icon_rects = protruding_icon_rects(
            &slots,
            &separators,
            height,
            mg,
            base_icon,
            m.dock_dot_row_height,
        );
        // v0.1.4: launch-bounce lift per item; a bouncing
        // icon protrudes exactly like a magnified one (shape
        // + comp-off bump), so it is never clipped or black.
        let bounce_offs: Vec<i32> = self.items.iter().map(|it| self.bounce_offset(it)).collect();
        {
            let (card_y, _) = dock_card_y_h(height, mg);
            for (i, &off) in bounce_offs.iter().enumerate() {
                if off <= 0 { continue; }
                let (cx, sz) = slots[i];
                let iy = dock_icon_top(height, mg, base_icon, sz, m.dock_dot_row_height) - off;
                if iy < card_y && !icon_rects.iter().any(|r| r.0 == cx - 3) {
                    icon_rects.push((cx - 3, iy - 3, sz + 6, sz + 6));
                } else if let Some(r) = icon_rects.iter_mut().find(|r| r.0 == cx - 3) {
                    r.1 = r.1.min(iy - 3);
                }
            }
        }
        let settled_hidden = self.hidden && self.slide >= 0.999;
        // v0.1.4 FIXED window: sized once for the widest the
        // bar can magnify to (targets simulated at every icon
        // centre + interpolation buffer), card re-centres
        // INSIDE it. Magnification used to configure_window
        // (move+resize) every frame — comp-off that exposes
        // the whole bar and makes the server repaint what was
        // under it, per frame, over RDP too. Now only the
        // Shape follows the card. INPUT shape stays card+icons
        // only, so the fixed transparent wings are
        // click-through; BOUNDING likewise (nothing unpainted
        // is ever shaped in).
        let fixed_inner = {
            let (resting_w, rslots) = dock_geometry(dock_end_padding(m.dock_padding, self.cfg.magnification), m.dock_gap, &widths);
            let mut widest = resting_w;
            if self.cfg.magnification {
                for (i, it) in self.items.iter().enumerate() {
                    if it.separator { continue; }
                    let px = (rslots[i].0 + rslots[i].1 / 2) as f64;
                    let sizes: Vec<i32> = self.items.iter().enumerate().map(|(j, jt)| {
                        if jt.separator { SEP_SLOT_W } else {
                            magnification_target(base_icon, m.dock_magnification, px,
                                (rslots[j].0 + rslots[j].1 / 2) as f64).round() as i32
                        }
                    }).collect();
                    widest = widest.max(dock_geometry(dock_end_padding(m.dock_padding, self.cfg.magnification), m.dock_gap, &sizes).0);
                }
                widest += base_icon / 2; // interpolation overshoot buffer
            }
            widest.max(total_w)
        };
        // Owner items 26/28: window geometry per edge.
        // bx = bar offset along the window's long axis;
        // slide moves the window outward to a 4 px reveal
        // strip on its own edge.
        let pos = self.cfg.position.clone();
        let vertical = self.vertical();
        let bx = mg + (fixed_inner - total_w) / 2;
        self.bar_bx = bx;
        let slide_dist = height + m.dock_bottom_margin - 4
            + if matches!(pos.as_str(), "bottom" | "right") { head } else { 0 };
        let slide_px = (self.slide * slide_dist as f64).round() as i32;
        let (win_w, win_h, x, y) = match pos.as_str() {
            "top" => {
                let ww = fixed_inner + 2 * mg;
                let wh = height + 2 * mg + head;
                let y = if settled_hidden { 4 - wh + mg } else {
                    m.dock_bottom_margin - mg - slide_px
                };
                (ww, wh, mon.x + (sw - ww) / 2, mon.y + y)
            }
            "left" => {
                let ww = height + 2 * mg + head;
                let wh = fixed_inner + 2 * mg;
                let x = if settled_hidden { 4 - ww + mg } else {
                    m.dock_bottom_margin - mg - slide_px
                };
                (ww, wh, mon.x + x, mon.y + (sh - wh) / 2)
            }
            "right" => {
                let ww = height + 2 * mg + head;
                let wh = fixed_inner + 2 * mg;
                let shown = sw - m.dock_bottom_margin - mg - head - height;
                let x = if settled_hidden { sw - 4 - mg } else { shown + slide_px };
                (ww.min((sw - x).max(1)), wh, mon.x + x, mon.y + (sh - wh) / 2)
            }
            _ => { // bottom (v0.0.18 clamp comment applies)
                let ww = fixed_inner + 2 * mg;
                let y = if settled_hidden {
                    sh - 4 - mg
                } else {
                    let shown = sh - height - m.dock_bottom_margin - mg - head;
                    shown + slide_px
                };
                let wh = if settled_hidden {
                    height + 2 * mg
                } else {
                    (height + 2 * mg + head).min((sh - y).max(1))
                };
                (ww, wh, mon.x + (sw - ww) / 2, mon.y + y)
            }
        };
        let _ = vertical;
        let aux = ConfigureWindowAux::new().x(x).y(y).width(win_w as u32).height(win_h as u32);
        // Item P3: while shown, keep the Dock stacked above
        // client windows so the bottom-edge reveal is visible
        // (and clickable) over a maximised application. But
        // never while our own context menu is open: the raise
        // would bury the menu under the Dock window (its lower
        // rows vanished behind the bar in the v0.0.14 P7 shot).
        let raise = !settled_hidden && !self.menu.is_open();
        let aux = if raise { aux.stack_mode(StackMode::ABOVE) } else { aux };
        // v0.1.4: fixed window — most animation frames have
        // identical geometry; do not re-configure/restack the
        // server every frame (the 400 ms restack check still
        // keeps us above clients that raise themselves).
        let cfg_key = (x, y, win_w, win_h, raise);
        if self.last_configure != cfg_key {
            self.last_configure = cfg_key;
            let _ = self.conn.configure_window(self.win, &aux);
        }
        // Item P3 follow-through (v0.0.14 daily-driver find): the
        // window is bar + popup margin on every side, and P3 stacks
        // it ABOVE clients — without an INPUT shape the transparent
        // margin swallows clicks meant for windows below (the
        // Reminders Add button sat under the top margin and never
        // received its press). Shape input to the bar itself
        // (v0.0.211: plus the protruding magnified-icon rects,
        // NOT the whole headroom, so the transparent headroom
        // stays click-through); the shadow margins stay
        // click-through, and the hidden state's on-screen strip
        // remains inside the shape so the bottom-edge reveal
        // still triggers.
        let shape_key = (total_w, height, mg, head, bx, icon_rects.clone());
        if self.shape_key != shape_key {
            self.shape_key = shape_key;
            // XFixes shape requests require the per-client version
            // handshake first (markhor-wm's comp.rs does the same):
            // without it the server treats us as a 1.0 client and
            // SetWindowShapeRegion fails silently.
            let _ = x11rb::protocol::xfixes::query_version(&self.conn, 5, 0);
            if let Ok(region) = self.conn.generate_id() {
                let (ix, iy, iw, ih) = map_rect(&pos, mg, head, bx, height, 0, 0, total_w, height + 6);
                let mut rects = vec![Rectangle {
                    x: ix as i16, y: iy as i16,
                    width: iw as u16, height: ih as u16,
                }];
                for &(rx, ry, rw, rh) in &icon_rects {
                    let (mx, my, mw, mh) = map_rect(&pos, mg, head, bx, height, rx, ry, rw, rh);
                    rects.push(Rectangle {
                        x: mx as i16, y: my as i16,
                        width: mw as u16, height: mh as u16,
                    });
                }
                let _ = x11rb::protocol::xfixes::create_region(&self.conn, region, &rects);
                let _ = x11rb::protocol::xfixes::set_window_shape_region(
                    &self.conn,
                    self.win,
                    x11rb::protocol::shape::SK::INPUT,
                    0,
                    0,
                    region,
                );
                let _ = x11rb::protocol::xfixes::destroy_region(&self.conn, region);
            }
        }
        // Item P3 follow-through (v0.0.14 watchdog audit): the
        // window is bar + popup margin, and in comp-off mode the
        // margin is painted with the wallpaper backdrop — so over
        // a maximised app the Dock sat inside a hard-edged grey
        // rectangle (the whole window). Bound the window to the
        // bar + its visible shadow halo (20 px; the blur's alpha
        // is ~0 beyond that) so the margin shows the app below.
        // The INPUT shape above is untouched (it is the bar
        // itself).
        //
        // v0.0.225 (owner: black border/corners in hide mode,
        // comp-off): the hidden state used to REMOVE the
        // BOUNDING shape, so the 4 px reveal strip was the
        // full rectangle and the unpainted rounded corners
        // rendered pure black on the bare server (measured
        // 12 px (0,0,0) squares at both strip ends). Keep the
        // SAME rounded shape while hidden (head == 0): the
        // strip centre stays inside the shape so hover/click
        // reveal is unchanged, and the corners show what is
        // beneath. Cache: identical geometry on unhide is a
        // correct hit (the shape was never removed); with
        // magnification the y differs by headroom, so the
        // helper re-shapes. Manual-shape paths below still
        // forget the cache. The card shape is BOUNDING-only
        // (shape_window_rounded_bounding): the old
        // shape_window_rounded also set INPUT, clobbering the
        // bar+icon INPUT shape owned above. With protruding
        // magnified icons the BOUNDING shape is the rounded
        // card (or halo) PLUS the icon rects, set manually —
        // and the cache is forgotten so a later card-only
        // shape can never cache-hit past it.
        // One radius for fill/stroke/shadow/shape (clamped
        // to half the card thickness; see dock_card_radius).
        let card_radius = dock_card_radius(m.dock_radius, height);
        let bkey = (
            total_w,
            height,
            mg,
            head,
            bx,
            settled_hidden,
            card_radius.round() as i32,
            icon_rects.clone(),
        );
        // Manual BOUNDING rects for this geometry (None =
        // comp-off card-only via the helper, hidden or
        // shown). Computed unconditionally: the
        // backdrop-clear path below re-applies exactly
        // these after its present.
        let bounding_rects: Option<Vec<Rectangle>> = if mg == 0 && icon_rects.is_empty() {
            None
        } else {
            let mut rects = if mg == 0 {
                let (mx, my, mw, mh) = map_rect(&pos, mg, head, bx, height, 0, 0, total_w, height);
                rounded_rects(mx, my, mw, mh, card_radius.round() as i32)
            } else {
                let halo = 20;
                // Card fills the bar; halo grows it evenly.
                let (mx, my, mw, mh) = map_rect(&pos, mg, head, bx, height,
                    -halo, -halo, total_w + 2 * halo, height + 2 * halo);
                rounded_rects(mx, my, mw, mh, (card_radius as i32 + halo).max(0))
            };
            for &(rx, ry, rw, rh) in &icon_rects {
                let (mx, my, mw, mh) = map_rect(&pos, mg, head, bx, height, rx, ry, rw, rh);
                rects.extend(rounded_rects(mx, my, mw, mh, icon_shape_radius(rw)));
            }
            Some(rects)
        };
        if self.shape_b_key != bkey {
            self.shape_b_key = bkey.clone();
            use x11rb::protocol::shape::SK;
            // Same XFixes handshake as the INPUT shape above.
            let _ = x11rb::protocol::xfixes::query_version(&self.conn, 5, 0);
            if let Some(rects) = &bounding_rects {
                markhor_render::forget_shaped_cache(self.win);
                markhor_render::drop_backing_store(&self.conn, self.win);
                markhor_render::note_shape_rects(self.win, rects);
                if let Ok(region) = self.conn.generate_id() {
                    let _ = x11rb::protocol::xfixes::create_region(&self.conn, region, rects);
                    let _ = x11rb::protocol::xfixes::set_window_shape_region(
                        &self.conn,
                        self.win,
                        SK::BOUNDING,
                        0,
                        0,
                        region,
                    );
                    let _ = x11rb::protocol::xfixes::destroy_region(&self.conn, region);
                }
            } else {
                // v0.0.53 comp-off, no protruding icon: shape
                // BOUNDING to the card itself (card fills the
                // bar comp-off, offset by headroom); corners
                // show the window/desktop beneath, no slab.
                let (mx, my, mw, mh) = map_rect(&pos, mg, head, bx, height, 0, 0, total_w, height);
                markhor_render::shape_window_rounded_bounding(
                    &self.conn, self.win, mx, my, mw, mh, card_radius,
                );
            }
        }
        // Retained-mode Dock (v0.0.36): one card/background node
        // plus one node per item (stable id hashed from the item
        // id, so a running-dot flip or a magnification size
        // change repaints only that item; items that merely
        // shift as the bar re-centres are recomposited from
        // their cached rasters). Item rasters are transparent
        // icon+dot over the card node — the scene recomposites
        // the damaged bounds, so presenting an item never
        // erases the card beneath it.
        let comp_off = markhor_x11::comp_off(&self.conn, self.root);
        let reduced = self.reduced();
        // v0.0.53: no wallpaper backdrop comp-off (stale slab).
        let wallpaper: Option<std::path::PathBuf> = None;

        // v0.1.4 Dock opacity (dock_alpha). Comp-on: true
        // alpha. Comp-off with an explicit slider value: X11
        // has no alpha without a compositor, so blend the
        // card toward the wallpaper's average colour and stay
        // opaque/shaped (no wallpaper slice over windows, no
        // black corners). Comp-off default (dock_alpha 0)
        // keeps the standing opaque card exactly.
        let card_alpha = m.effective_dock_alpha(t.colors.surface_alpha);
        let card_fill = if mg == 0 {
            if m.dock_alpha <= 0.0 || card_alpha >= 0.999 {
                t.colors.c(&t.colors.surface).with_alpha(1.0)
            } else {
                let bg = self.wallpaper_file(&t)
                    .and_then(|p| markhor_render::image_average_rgb(&p))
                    .unwrap_or_else(|| { let c = t.colors.c(&t.colors.background); (c.0, c.1, c.2) });
                blend_over(t.colors.c(&t.colors.surface), bg, card_alpha)
            }
        } else {
            t.colors.c(&t.colors.surface).with_alpha(card_alpha)
        };
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let bg_version = {
            let mut v = VersionBuilder::new();
            // v0.1.4: NOT x/y — the card's pixels do not depend
            // on screen position (no backdrop), and including
            // them re-rastered the card + shadow on every
            // re-centre step of a magnification sweep.
            v.u64(self.theme.generation)
                .bool(comp_off)
                .bool(reduced)
                .f64(card_fill.0).f64(card_fill.1).f64(card_fill.2).f64(card_fill.3)
                .i32(total_w)
                .i32(bx)
                .i32(height)
                .i32(mg)
                .i32(head)
                .str(&pos)
                .bool(self.xdnd_hover.is_some())
                .str(wallpaper.as_deref().and_then(|p| p.to_str()).unwrap_or(""));
            v.finish()
        };
        let mut specs: Vec<NodeSpec> = vec![NodeSpec::new(
            1,
            Bounds::new(0, 0, win_w, win_h),
            bg_version,
        )];
        for (i, item) in self.items.iter().enumerate() {
            let (cx, slot_w) = slots[i];
            let iy = dock_icon_top(height, mg, base_icon, slot_w, m.dock_dot_row_height) - bounce_offs[i];
            // Node bounds grow upward with a protruding
            // magnified icon (bar-relative top may be
            // negative); the painter compensates so bar
            // coordinates stay the drawing space.
            let node_top = if item.separator { 0 } else { iy.min(0) };
            let id = {
                let mut v = VersionBuilder::new();
                v.str("dock-item").str(&item.id);
                v.finish()
            };
            let version = {
                let mut v = VersionBuilder::new();
                v.u64(self.theme.generation)
                    .str(&t.icon_theme)
                    .bool(m.mac_style_icons)
                    .str(&item.label)
                    .str(&item.icon)
                    .str(&item.categories)
                    // Live Calendar icon: the painted date, so
                    // the retained raster can never carry
                    // yesterday (or the pack's baked 26) across
                    // midnight. "" for every other item.
                    .str(&markhor_render::dynamic_icon_version(&item.icon, &item.categories))
                    .bool(item.running && self.cfg.show_indicators)
                    .bool(self.is_launching(item))
                    .bool(self.press.as_ref()
                        .map(|(id, _, d)| id == &item.id && !d).unwrap_or(false))
                    .bool(item.separator)
                    .bool(self.kb_focus == Some(i))
                    .bool(comp_off)
                    .i32(slot_w)
                    .i32(bounce_offs[i])
                    .f64(card_fill.0).f64(card_fill.1).f64(card_fill.2)
                    .i32(iy)
                    .i32(node_top)
                    .i32(height)
                    .i32(mg)
                    .str(&pos);
                v.finish()
            };
            let (nx, ny, nw, nh) = map_rect(&pos, mg, head, bx, height,
                cx, node_top, slot_w, height - node_top);
            specs.push(NodeSpec::new(id, Bounds::new(nx, ny, nw, nh), version));
        }

        // v0.0.18 (D1): the BOUNDING shape clips DRAWING as
        // well as display on the bare server, so a present()
        // could never clear margin pixels outside the shape —
        // the opaque wallpaper backdrop painted during the
        // startup race (comp_off() true before markhor-wm published
        // _MARKHOR_COMPOSITOR) stayed in the pixmap forever and the
        // compositor showed it as a slab around the Dock.
        // Comp-on, drop the shape for the present (display
        // goes through the overlay, which now clips by the
        // shape itself) and re-apply it after; the INPUT
        // shape is separate and untouched. Comp-off the shape
        // is what hides the margin, so it stays. Retained-mode:
        // force a full present so every margin pixel is
        // rewritten while the shape is dropped.
        let clear_shape = self.backdrop_stale && !self.hidden && !comp_off;
        if clear_shape {
            use x11rb::protocol::shape::{self, SK, SO};
            // Full-rectangle shape (not mask-None removal,
            // which did not reliably unclip drawing here):
            // present() can then write every margin pixel.
            let full = [x11rb::protocol::xproto::Rectangle {
                x: 0,
                y: 0,
                width: win_w as u16,
                height: win_h as u16,
            }];
            let _ = shape::rectangles(
                &self.conn,
                SO::SET,
                SK::BOUNDING,
                x11rb::protocol::xproto::ClipOrdering::UNSORTED,
                self.win,
                0,
                0,
                &full,
            );
            // Manual shape: the shaped cache no longer
            // describes the server state (v0.0.211).
            markhor_render::forget_shaped_cache(self.win);
            markhor_render::note_shape_rects(self.win, &[]); // full present, no GC clip
            let _ = self.conn.flush();
            self.scene.invalidate_present();
        }

        let items = self.items.clone();
        let item_ids: Vec<u64> = items.iter().map(|item| {
            let mut v = VersionBuilder::new();
            v.str("dock-item").str(&item.id);
            v.finish()
        }).collect();
        let show_indicators = self.cfg.show_indicators;
        let launching_id = self.bounce.as_ref().map(|(id, _)| id.clone());
        let pressed_id = self.press.as_ref()
            .filter(|(_, _, dragging)| !dragging)
            .map(|(id, _, _)| id.clone());
        let drop_hover = self.xdnd_hover.is_some();
        let kb_focus = self.kb_focus;
        let icons = &mut self.icons;
        let conn = &self.conn;
        let win = self.win;
        let perf_stats = self.scene.frame(
            conn,
            win,
            win_w,
            win_h,
            &specs,
            &mut |id, ctx, _node_w, _node_h| {
                if id == 1 {
                    // Item I5 comp-off backdrop: no compositor
                    // means the margin's alpha would render
                    // black — paint the wallpaper region behind
                    // the bar instead.
                    if let Some(p) = &wallpaper {
                        markhor_render::paint_wallpaper_region(ctx, p, sw as i32, sh as i32, x, y, total_w + 2 * mg, height + 2 * mg + head);
                    }
                    // r300fix3: the card fills the bar in
                    // every state (the mg/headroom margin in
                    // map_rect is the shadow room); mapped
                    // per edge (26/28). The old comp-on
                    // inset (4, 2, -8, -8) double-counted
                    // that margin and squeezed the ends/top.
                    let (bu, bv, bw, bh) =
                        (0.0, 0.0, total_w as f64, height as f64);
                    let (cx0, cy0, cw0, ch0) = map_rect_f(&pos, mg as f64, head as f64,
                        bx as f64, height as f64, bu, bv, bw, bh);
                    if !reduced && mg > 0 {
                        markhor_render::draw_shadow(ctx, &m, cx0, cy0, cw0, ch0, card_radius);
                    }
                    let fill = card_fill;
                    markhor_render::fill_rounded(ctx, cx0, cy0, cw0, ch0, card_radius, fill);
                    if drop_hover {
                        // S4-017/018: an XDND drag is over the Dock.
                        markhor_appkit::draw_drop_ring(ctx, cx0, cy0, cw0, ch0, card_radius, &t);
                    } else {
                        markhor_render::stroke_rounded(ctx, cx0, cy0, cw0, ch0, card_radius, t.colors.c(&t.colors.border).with_alpha(0.6), 1.0);
                        // Top inner highlight: the glass edge
                        // that separates card from wallpaper.
                        markhor_render::stroke_rounded(ctx, cx0 + 1.0, cy0 + 1.0, cw0 - 2.0, ch0 - 2.0, (card_radius - 1.0).max(0.0),
                            markhor_theme::Rgba(1.0, 1.0, 1.0, if t.mode == "light" { 0.35 } else { 0.10 }), 1.0);
                    }
                    return;
                }
                // Item node: node-local (0,0) is the slot's
                // top-left in bar coords; draw in bar coords.
                let Some(i) = item_ids.iter().position(|&iid| iid == id) else {
                    return;
                };
                let item = &items[i];
                let (cx, slot_w) = slots[i];
                let iy = dock_icon_top(height, mg, base_icon, slot_w, m.dock_dot_row_height) - bounce_offs[i];
                let node_top = if item.separator { 0 } else { iy.min(0) };
                // Node-local origin: mapped node bounds.
                let (nox, noy, _, _) = map_rect(&pos, mg, head, bx, height,
                    cx, node_top, slot_w, height - node_top);
                let local = |u: f64, v: f64, w: f64, h: f64| {
                    let (x, y, w, h) = map_rect_f(&pos, mg as f64, head as f64,
                        bx as f64, height as f64, u, v, w, h);
                    (x - nox as f64, y - noy as f64, w, h)
                };
                if item.separator {
                    // macOS separator: hairline inset well
                    // inside the card, not a full-height rule.
                    markhor_render::set(ctx, t.colors.c(&t.colors.text).with_alpha(0.22));
                    let (scy, sch) = dock_card_y_h(height, mg);
                    let inset = (m.dock_padding + 7).max(8);
                    let (sx, sy, sw2, sh2) = local(
                        cx as f64 + ((SEP_SLOT_W - 1) / 2) as f64,
                        (scy + inset) as f64, 1.0,
                        (sch - 2 * inset).max(1) as f64);
                    ctx.rectangle(sx, sy, sw2, sh2);
                    let _ = ctx.fill();
                    return;
                }
                let sz = slot_w;
                // v0.0.211 comp-off: the protruding part of a
                // magnified icon sits in BOUNDING-shaped
                // window area above the card. Transparent
                // pixels there render BLACK on the bare
                // server, so paint an opaque surface bump
                // behind the protrusion, clipped to above
                // the card top and corner-matched to the
                // shape rect (icon_shape_radius) — no shaped
                // pixel is left unpainted. Comp-on alpha
                // blends, so the icon floats as before.
                let (card_y, _) = dock_card_y_h(height, mg);
                if mg == 0 && (sz > base_icon || bounce_offs[i] > 0) && iy < card_y {
                    ctx.save().unwrap();
                    let (qx, qy, qw, qh) = local(cx as f64, iy as f64, sz as f64, (card_y - iy) as f64);
                    ctx.rectangle(qx, qy, qw, qh);
                    ctx.clip();
                    let (qx, qy, qw, qh) = local(cx as f64, iy as f64, sz as f64, sz as f64);
                    markhor_render::fill_rounded(ctx, qx, qy, qw, qh,
                        icon_shape_radius(sz) as f64, card_fill.with_alpha(1.0));
                    // R52: no border stroke — the stroked full-icon box read as a black shadow box.
                    ctx.restore().unwrap();
                }
                // Press feedback: icon dips to 90% under the
                // pointer (macOS), centred in its slot.
                let pressed = pressed_id.as_deref() == Some(item.id.as_str());
                let (bu, bv, isz) = if pressed {
                    let s2 = sz as f64 * 0.90;
                    (cx as f64 + (sz as f64 - s2) / 2.0,
                     iy as f64 + (sz as f64 - s2) / 2.0, s2)
                } else {
                    (cx as f64, iy as f64, sz as f64)
                };
                let (ix, iy2, _, _) = local(bu, bv, isz, isz);
                icons.draw_icon_app(ctx, &item.icon, &item.label, &item.categories, ix, iy2, isz);
                if kb_focus == Some(i) {
                    // R5 visible keyboard focus: accent ring
                    // at the shared focus_ring_width token.
                    markhor_render::stroke_rounded(ctx, ix - 2.0, iy2 - 2.0,
                        isz + 4.0, isz + 4.0, m.radius_xl,
                        t.colors.c(&t.colors.accent), m.focus_ring_width);
                }
                let launching = launching_id.as_deref() == Some(item.id.as_str());
                if launching || (item.running && show_indicators) {
                    let dot_y = dock_dot_y(height, mg, base_icon, m.dock_dot_row_height);
                    let (dx, dy, _, _) = local(cx as f64 + sz as f64 / 2.0, dot_y, 0.0, 0.0);
                    // R52 subtle dot only.
                    let dot_col = if launching && !item.running {
                        t.colors.c(&t.colors.accent).with_alpha(0.95)
                    } else {
                        t.colors.c(&t.colors.text).with_alpha(0.55)
                    };
                    markhor_appkit::draw_dot(ctx, dx, dy,
                        markhor_appkit::DOT_R_SMALL, dot_col);
                    if launching && !item.running {
                        markhor_appkit::draw_state_cue_ring(ctx, dx, dy,
                            markhor_appkit::DOT_R_SMALL, dot_col, &m);
                    }
                }
            },
        );
        if clear_shape {
            self.backdrop_stale = false;
            // Re-apply the bounding shape right away (the
            // shape block above already recorded this key):
            // exactly the rects computed for this geometry,
            // halo + protruding icons included.
            self.shape_b_key = bkey;
            if let Some(rects) = &bounding_rects {
                markhor_render::forget_shaped_cache(self.win);
                markhor_render::drop_backing_store(&self.conn, self.win);
                markhor_render::note_shape_rects(self.win, rects);
                if let Ok(region) = self.conn.generate_id() {
                    let _ = x11rb::protocol::xfixes::create_region(&self.conn, region, rects);
                    let _ = x11rb::protocol::xfixes::set_window_shape_region(
                        &self.conn,
                        self.win,
                        x11rb::protocol::shape::SK::BOUNDING,
                        0,
                        0,
                        region,
                    );
                    let _ = x11rb::protocol::xfixes::destroy_region(&self.conn, region);
                }
            } else {
                let (mx, my, mw, mh) = map_rect(&pos, mg, head, bx, height, 0, 0, total_w, height);
                markhor_render::shape_window_rounded_bounding(
                    &self.conn, self.win, mx, my, mw, mh, card_radius,
                );
            }
            let _ = self.conn.flush();
        }
        {
            // v0.0.180 geometry log (deduped) for the
            // centring proof: gaps must match.
            let (cy, ch) = dock_card_y_h(height, mg);
            let top = dock_icon_top(height, mg, base_icon, base_icon,
                m.dock_dot_row_height);
            let line = format!(
                "DOCK_GEOMETRY height={} mg={} headroom={} card_y={} card_h={} icon_top={} icon={} dot_y={} top_gap={} bottom_gap={}",
                height, mg, head, cy, ch, top, base_icon,
                dock_dot_y(height, mg, base_icon, m.dock_dot_row_height) as i32,
                top - cy,
                (cy + ch) - (top + base_icon + (m.dock_dot_row_height - 2).max(0)));
            if line != self.geom_log {
                self.geom_log = line.clone();
                println!("{}", line);
            }
        }
        if !self.animating_frame {
            self.publish_strut(total_w, height);
            self.publish_icon_centres();
        }
        if self.perf_out.is_some() {
            use std::io::Write as _;
            let line = format!(
                "DOCK_FRAME t_us={} draw_us={} painted={}/{} presented_px={} total_w={} pointer_x={} motion={} expose={} motion_xtime={} slide={:.3}\n",
                self.perf_start.elapsed().as_micros(),
                perf_t0.elapsed().as_micros(),
                perf_stats.nodes_painted, perf_stats.nodes_total,
                perf_stats.presented_px, total_w, self.pointer_x,
                self.perf_motion, self.perf_expose, self.perf_motion_xtime, self.slide);
            self.perf_lines += 1;
            let flush = self.perf_lines % 30 == 0;
            if let Some(out) = self.perf_out.as_mut() {
                let _ = out.write_all(line.as_bytes());
                if flush { let _ = out.flush(); }
            }
        }
    }

    /// v0.0.19: publish resting (unmagnified) icon centres on the
    /// root window as _MARKHOR_DOCK_ICON_CENTERS, lines "key\tx\ty",
    /// plus full icon rects as _MARKHOR_DOCK_ICON_RECTS, lines
    /// "key\tx\ty\tw\th" (2026-12-28: animations originate from
    /// the icon rect),
    /// so markhor-wm can aim the genie/scale minimise at the app's own
    /// Dock icon instead of screen centre. Keys: item id, label,
    /// exec basename, and — for running items — the window's real
    /// WM_CLASS/instance (the exact key the WM looks up). The
    /// shown-position centre is published even while auto-hidden:
    /// the genie still pours into where the Dock lives.
    /// EWMH strut when reserve_space is on (owner items
    /// 26/28): the WM work area excludes this edge's band.
    /// Overlay default deletes the property.
    fn publish_strut(&mut self, total_w: i32, height: i32) {
        // R28: primary monitor; inset from the screen edge.
        let mon = markhor_x11::primary_monitor(&self.conn, self.screen);
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let m = &self.theme.metrics;
        let band = (height + m.dock_bottom_margin + m.spacing_md).max(0);
        let thick = match self.pos() {
            "left" => (mon.x + band).max(0) as u32,
            "right" => (sw as i32 - (mon.right() - band)).max(0) as u32,
            "top" => (mon.y + band).max(0) as u32,
            _ => (sh as i32 - (mon.bottom() - band)).max(0) as u32,
        };
        let start = match self.pos() {
            "left" | "right" => (mon.y + (mon.h - total_w) / 2).max(0) as u32,
            _ => (mon.x + (mon.w - total_w) / 2).max(0) as u32,
        };
        let end = start + total_w.max(0) as u32;
        let mut v = [0u32; 12];
        if self.cfg.reserve_space {
            match self.pos() {
                "left" => { v[0] = thick; v[4] = start; v[5] = end; }
                "right" => { v[1] = thick; v[6] = start; v[7] = end; }
                "top" => { v[2] = thick; v[8] = start; v[9] = end; }
                _ => { v[3] = thick; v[10] = start; v[11] = end; }
            }
        }
        if self.last_strut == Some(v) {
            return;
        }
        self.last_strut = Some(v);
        if self.cfg.reserve_space {
            let _ = self.conn.change_property32(
                x11rb::protocol::xproto::PropMode::REPLACE, self.win,
                self.atoms.net_wm_strut_partial, AtomEnum::CARDINAL, &v);
        } else {
            let _ = self.conn.delete_property(self.win, self.atoms.net_wm_strut_partial);
        }
        let _ = self.conn.flush();
    }

    fn publish_icon_centres(&mut self) {
        // R28: icon rects are root coords on the primary.
        let mon = markhor_x11::primary_monitor(&self.conn, self.screen);
        let (sw, sh) = (mon.w, mon.h);
        // Signature gate: draw() runs per motion event while
        // magnifying; only recompute (incl. WM_CLASS lookups)
        // when items/geometry actually changed.
        // R83: hash, don't format — the Debug-string sig
        // allocated ~1 KB per glide frame.
        let sig = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (sw, sh, &self.cfg.position, self.base_icon(),
             self.theme.metrics.dock_padding, self.theme.metrics.dock_gap,
             self.theme.metrics.dock_bottom_margin, self.margin(),
             self.cfg.magnification).hash(&mut h);
            for i in &self.items {
                (&i.id, &i.label, &i.exec, i.running_win, i.separator).hash(&mut h);
                if let Some(e) = &i.entry {
                    (&e.id, &e.startup_wm_class).hash(&mut h);
                }
            }
            h.finish()
        };
        if sig == self.centres_sig {
            return;
        }
        self.centres_sig = sig;
        let m = &self.theme.metrics;
        let base = self.base_icon();
        let widths: Vec<i32> = self.items.iter().map(|i| if i.separator { SEP_SLOT_W } else { base }).collect();
        let (total, slots) = dock_geometry(dock_end_padding(m.dock_padding, self.cfg.magnification), m.dock_gap, &widths);
        let height = dock_height(base, m.dock_padding, m.dock_dot_row_height);
        let mg = self.margin();
        // Resting icon rect per edge (shown position even
        // while auto-hidden: genie aims where the dock lives).
        let along0 = match self.pos() {
            "left" | "right" => mon.y + (sh - total) / 2,
            _ => mon.x + (sw - total) / 2,
        };
        let icon_v = dock_icon_top(height, mg, base, base, m.dock_dot_row_height);
        let rect_of = |slot_u: i32, sz: i32| -> (i32, i32) {
            match self.pos() {
                "top" => (along0 + slot_u,
                          mon.y + m.dock_bottom_margin + height - icon_v - sz),
                "left" => (mon.x + m.dock_bottom_margin + height - icon_v - sz,
                           along0 + slot_u),
                "right" => (mon.right() - m.dock_bottom_margin - height + icon_v,
                            along0 + slot_u),
                _ => (along0 + slot_u,
                      mon.bottom() - height - m.dock_bottom_margin + icon_v),
            }
        };
        let mut lines: Vec<String> = Vec::new();
        let mut rect_lines: Vec<String> = Vec::new();
        for (i, item) in self.items.iter().enumerate() {
            let (slot_x, sz) = slots[i];
            let (cx, icon_top) = rect_of(slot_x, sz);
            if !item.separator {
                let centre_x = cx + sz / 2;
                let cy = icon_top + sz / 2;
                let mut keys = vec![item.id.clone(), item.label.clone()];
                if let Some(exec) = item.exec.as_ref().and_then(|e| e.first()) {
                    keys.push(exec.rsplit('/').next().unwrap_or(exec.as_str()).to_string());
                }
                if let Some(entry) = &item.entry {
                    keys.push(entry.id.clone());
                    if let Some(wm) = &entry.startup_wm_class {
                        keys.push(wm.clone());
                    }
                }
                if let Some(w) = item.running_win {
                    let (instance, class) = markhor_x11::window_class(&self.conn, w);
                    keys.push(class);
                    keys.push(instance);
                }
                for k in keys {
                    if k.is_empty() || k.contains('\t') || k.contains('\n') {
                        continue;
                    }
                    let line = format!("{}\t{}\t{}", k, centre_x, cy);
                    if !lines.contains(&line) {
                        lines.push(line);
                    }
                    // Full icon rect: window animations
                    // originate from / pour into this rect,
                    // not a centre point (2026-12-28).
                    let rline = format!("{}\t{}\t{}\t{}\t{}", k, cx, icon_top, sz, sz);
                    if !rect_lines.contains(&rline) {
                        rect_lines.push(rline);
                    }
                }
            }
        }
        let payload = lines.join("\n");
        let rect_payload = rect_lines.join("\n");
        if payload == self.published_centres && rect_payload == self.published_rects {
            return;
        }
        self.published_centres = payload.clone();
        self.published_rects = rect_payload.clone();
        for (atom_name, value) in [
            (&b"_MARKHOR_DOCK_ICON_CENTERS"[..], &payload),
            (&b"_MARKHOR_DOCK_ICON_RECTS"[..], &rect_payload),
        ] {
            if let Ok(cookie) = self.conn.intern_atom(false, atom_name) {
                if let Ok(reply) = cookie.reply() {
                    markhor_x11::set_str_property(
                        &self.conn,
                        self.root,
                        reply.atom,
                        AtomEnum::STRING.into(),
                        value,
                    );
                }
            }
        }
        let _ = self.conn.flush();
    }

    /// v0.0.31: follow _MARKHOR_LAUNCHPAD_OPEN (published by
    /// markhor-launcher). Unmap while Markpad is open so the Dock
    /// can never stack over the veil; remap + redraw on close
    /// (Esc, veil click, app launch and the popup-epoch close
    /// all funnel through the launcher's hide()). Polled every
    /// loop pass as well as on PropertyNotify, so a missed
    /// notification cannot strand either state. While hidden,
    /// a 2 s liveness check guards against a crashed launcher
    /// leaving the property set: no mapped markhor-launcher window
    /// on the root means the property is stale.
    fn sync_launchpad(&mut self) {
        let mut open = markhor_x11::get_cardinals(&self.conn, self.root, self.launchpad_atom)
            .first()
            .copied()
            .unwrap_or(0)
            == 1;
        if open && self.launchpad_hidden && self.lp_check_at.elapsed() > std::time::Duration::from_secs(2) {
            self.lp_check_at = std::time::Instant::now();
            if !self.launcher_window_mapped() {
                open = false;
                println!("DOCK_LAUNCHPAD_STALE cleared (no mapped markhor-launcher)");
            }
        }
        if open && !self.launchpad_hidden {
            self.launchpad_hidden = true;
            self.lp_check_at = std::time::Instant::now();
            self.hide_label();
            self.label_pending = None;
            self.pointer_x = -1;
            self.hover = -1;
            let _ = self.conn.unmap_window(self.win);
            let _ = self.conn.flush();
            println!("DOCK_HIDDEN launchpad-open");
            markhor_core::log("markhor-dock", "DOCK_HIDDEN launchpad-open");
        } else if !open && self.launchpad_hidden {
            self.launchpad_hidden = false;
            let _ = self.conn.map_window(self.win);
            self.scene.invalidate_present();
            let _ = self.conn.flush();
            self.draw();
            println!("DOCK_SHOWN launchpad-closed");
            markhor_core::log("markhor-dock", "DOCK_SHOWN launchpad-closed");
        }
    }

    /// v0.0.249 (owner bug: floating Dock above the lock
    /// screen): while a viewable _MARKHOR_LOCK window
    /// exists the Dock unmaps outright — no stacking race
    /// can show it, and a killed lock leaves no stale
    /// property behind (the window itself is the signal).
    /// Checked on the same 400 ms cadence as the restack.
    fn sync_lock(&mut self) {
        if self.lock_check_at.elapsed().as_millis() < 300 { return; }
        self.lock_check_at = std::time::Instant::now();
        let children = self.conn.query_tree(self.root).ok()
            .and_then(|c| c.reply().ok())
            .map(|tree| tree.children)
            .unwrap_or_default();
        if children != self.lock_children {
            self.lock_candidates = children.iter().copied()
                .filter(|w| *w != self.win
                    && !markhor_x11::get_cardinals(&self.conn, *w, self.atoms.markhor_lock).is_empty())
                .collect();
            self.lock_children = children;
        }
        let locked = self.lock_candidates.iter().any(|w| {
            self.conn.get_window_attributes(*w).ok()
                .and_then(|c| c.reply().ok())
                .map(|a| a.map_state == MapState::VIEWABLE)
                .unwrap_or(false)
        });
        if locked && !self.lock_hidden {
            self.lock_hidden = true;
            self.hide_label();
            self.label_pending = None;
            let _ = self.conn.unmap_window(self.win);
            let _ = self.conn.flush();
            println!("DOCK_HIDDEN lock-screen");
            markhor_core::log("markhor-dock", "DOCK_HIDDEN lock-screen");
        } else if !locked && self.lock_hidden {
            self.lock_hidden = false;
            if !self.launchpad_hidden {
                let _ = self.conn.map_window(self.win);
                self.scene.invalidate_present();
                let _ = self.conn.flush();
                self.draw();
            }
            println!("DOCK_SHOWN lock-gone");
            markhor_core::log("markhor-dock", "DOCK_SHOWN lock-gone");
        }
    }

    fn launcher_window_mapped(&self) -> bool {
        let Ok(cookie) = self.conn.query_tree(self.root) else { return true };
        let Ok(tree) = cookie.reply() else { return true };
        for child in tree.children {
            let name = markhor_x11::get_text_property(&self.conn, child, AtomEnum::WM_NAME.into(), &self.atoms);
            if name.as_deref() == Some("markhor-launcher") {
                if let Ok(c) = self.conn.get_window_attributes(child) {
                    if let Ok(attrs) = c.reply() {
                        if attrs.map_state == MapState::VIEWABLE {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    /// v0.0.41: the hover label window is REUSED (created once,
    /// then configure + map/unmap) with a retained scene —
    /// backdrop (comp-off wallpaper region) / card / text
    /// nodes — instead of create+destroy per hover (the
    /// deferred "dock label needs window reuse" item). A
    /// re-show of the same label repaints 0 nodes; a different
    /// label repaints the text node (plus the backdrop when
    /// the position moved comp-off). Present is forced full
    /// after every unmap/remap (unmapped contents are
    /// undefined without backing store — the v0.0.14 black
    /// label), so presented px is the label area, as before.
    /// Named delta: label text grayscale AA on its transparent
    /// retained raster.
    fn show_label(&mut self, text: &str, center_x_root: i32) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let gen = self.theme.generation;
        let mut surf0 = markhor_render::new_surface(4, 4);
        let ctx0 = cairo::Context::new(&surf0).unwrap();
        let (tw, _th) = markhor_render::text_size(&ctx0, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, text);
        drop(ctx0);
        let _ = &mut surf0;
        // R207: shared tooltip geometry (was small+1pt
        // with 12px pads, its own size family).
        // R223: cap at screen width less margins and
        // ellipsise — a long app name painted off-screen.
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let max_tw = (sw as f64 - 2.0 * m.spacing_xs.max(0) as f64
            - 2.0 * m.spacing_md.max(0) as f64).max(0.0);
        let tw = tw.min(max_tw);
        let (tw2, th2) = markhor_appkit::tooltip_geom(tw, &m);
        let (w, h) = (tw2.ceil() as i32, th2.ceil() as i32);
        let thick = dock_height(self.base_icon(), m.dock_padding, m.dock_dot_row_height);
        let edge = m.spacing_xs.max(0);
        let gap = m.spacing_sm.max(0);
        // The label must clear the MAGNIFIED icon, not
        // the resting card: it sat on the protruding
        // icon's top (owner r300 screenshot class).
        // Protrusion = current largest icon over base
        // (the hovered one is the largest by construction).
        let protrusion = if self.cfg.magnification {
            (0..self.items.len()).map(|i| self.display_size(i))
                .max().unwrap_or(self.base_icon()) - self.base_icon()
        } else { 0 }.max(0);
        let (label_x, y) = match self.pos() {
            "top" => ((center_x_root - w / 2).clamp(edge, (sw as i32 - w - edge).max(edge)),
                      thick + protrusion + m.dock_bottom_margin + gap),
            "left" => (thick + protrusion + m.dock_bottom_margin + gap,
                       (center_x_root - h / 2).clamp(edge, (sh as i32 - h - edge).max(edge))),
            "right" => (sw as i32 - thick - protrusion - m.dock_bottom_margin - w - gap,
                        (center_x_root - h / 2).clamp(edge, (sh as i32 - h - edge).max(edge))),
            _ => ((center_x_root - w / 2).clamp(edge, (sw as i32 - w - edge).max(edge)),
                  sh as i32 - thick - protrusion - m.dock_bottom_margin - h - gap),
        };
        let win = match self.label_win {
            Some(win) => win,
            None => match markhor_x11::create_argb_window(
                &self.conn,
                self.screen,
                self.root,
                label_x as i16,
                y as i16,
                w as u16,
                h as u16,
                self.visual,
                self.colormap,
                EventMask::NO_EVENT,
                true,
            ) {
                Ok(win) => {
                    self.label_win = Some(win);
                    win
                }
                Err(_) => return,
            },
        };
        let _ = self.conn.configure_window(
            win,
            &ConfigureWindowAux::new().x(label_x).y(y).width(w as u32).height(h as u32),
        );
        // Map BEFORE presenting: drawing to an unmapped window
        // without backing store is discarded by the X server, so
        // the old present-then-map order showed a pure-black label
        // (found in the v0.0.14 P3 shot: an 80x20 black rect above
        // the dock with no text).
        let was_shown = self.label_shown;
        let _ = self.conn.map_window(win);
        // S4-008: RAISE on every show. The reused label window
        // kept its original stacking, so once an app window
        // existed the label mapped BELOW the WM frames and was
        // invisible in normal use (xwininfo-proven).
        let _ = self.conn.configure_window(win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
        let _ = self.conn.flush();
        if !was_shown {
            self.label_scene.invalidate_present();
        }
        self.label_shown = true;
        // v0.0.53: shaped opaque label comp-off, no backdrop.
        let comp_off = markhor_x11::comp_off(&self.conn, self.root);
        if comp_off {
            markhor_render::shape_window_rounded(&self.conn, win, 0, 0, w, h, m.radius_sm);
        } else {
            markhor_render::clear_window_shape(&self.conn, win);
        }
        let wallpaper: Option<std::path::PathBuf> = None;
        let text_w = ((tw.ceil() as i32) + 2 * m.spacing_md).clamp(1, w);
        let text_x = (w - text_w) / 2;
        let ver = |tag: &str, extra: &dyn Fn(&mut VersionBuilder)| -> u64 {
            let mut v = VersionBuilder::new();
            v.str(tag).u64(gen).str(&t.mode);
            extra(&mut v);
            v.finish()
        };
        let specs = vec![
            NodeSpec::new(
                1,
                Bounds::new(0, 0, w, h),
                ver("dock-label-backdrop", &|v: &mut VersionBuilder| {
                    v.bool(comp_off);
                    if comp_off {
                        // Wallpaper region depends on position;
                        // comp-on the backdrop is empty and a move
                        // must not repaint it.
                        v.i32(label_x).i32(y);
                    }
                    if let Some(p) = &wallpaper {
                        v.str(&p.to_string_lossy());
                    }
                }),
            ),
            NodeSpec::new(2, Bounds::new(0, 0, w, h), ver("dock-label-card", &|_| {})),
            NodeSpec::new(
                3,
                Bounds::new(text_x, 0, text_w, h),
                ver("dock-label-text", &|v: &mut VersionBuilder| {
                    v.str(text);
                }),
            ),
        ];
        let text = text.to_string();
        let painter = &mut |id, ctx: &cairo::Context, _nw, _nh| match id {
            1 => {
                if let Some(p) = &wallpaper {
                    markhor_render::paint_wallpaper_region(ctx, p, sw as i32, sh as i32, label_x, y, w, h);
                }
            }
            2 => {
                markhor_appkit::draw_popup_card(ctx, 0.0, 0.0, w as f64,
                    h as f64, m.radius_sm, m.popup_card_alpha(comp_off), &t);
            }
            _ => {
                let mut fo = cairo::FontOptions::new().unwrap();
                fo.set_antialias(cairo::Antialias::Gray);
                ctx.set_font_options(&fo);
                markhor_render::draw_text_box_vcenter(ctx, m.spacing_md.max(0) as f64, 0.0, tw, h as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &text, true);
            }
        };
        self.label_scene.frame(&self.conn, win, w, h, &specs, painter);
        // v0.1.4 stage 2: tooltip rises into place on first
        // show (moving between icons stays 1:1, like macOS).
        if !was_shown && m.animations_on() {
            self.label_anim = Some((markhor_appkit::Entrance::named(
                m.motion_ms(markhor_theme::MotionKind::Menu), "dock-tooltip"),
                label_x, y));
            self.dirty = true;
            if let Some((e, fx, fy)) = &self.label_anim {
                markhor_appkit::slide_window(&self.conn, win, *fx,
                    fy + e.offset(&m).round() as i32);
            }
        } else if let Some((_, fx, fy)) = &mut self.label_anim {
            *fx = label_x; *fy = y;
        }
        let _ = self.conn.flush();
    }

    fn hide_label(&mut self) {
        if self.label_shown {
            if let Some(w) = self.label_win {
                let _ = self.conn.unmap_window(w);
                let _ = self.conn.flush();
            }
            self.label_shown = false;
            self.label_anim = None;
        }
    }

    fn item_center_root(&self, idx: usize) -> i32 {
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let (total_w, _, _) = self.layout();
        let dock_x = if self.vertical() {
            (sh as i32 - total_w) / 2
        } else {
            (sw as i32 - total_w) / 2
        };
        for (x, w, i) in &self.hits {
            if *i == idx {
                return dock_x + x + w / 2;
            }
        }
        dock_x + total_w / 2
    }

    /// 2026-12-19: open a Dock menu anchored directly above
    /// `icon` (None = the empty-bar menu, centred on the
    /// click). The card is measured exactly (appkit
    /// card_size), centred on the icon's live centre, and its
    /// bottom sits spacing_sm above the Dock card — or above
    /// the icon itself when magnification/bounce protrudes it
    /// past the card top, so the menu never covers the icon
    /// it belongs to and never floats. Clamped on screen for
    /// the first/last icons.
    fn open_menu_above(&mut self, icon: Option<usize>, click_x: i32, items: Vec<markhor_appkit::MenuItem>) {
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let m = self.theme.metrics.clone();
        let (_, height, _) = self.layout();
        // Centre-facing card edge (anchor) per position.
        let card_top = match self.pos() {
            "top" => height + m.dock_bottom_margin,
            "left" => height + m.dock_bottom_margin,
            "right" => sw as i32 - height - m.dock_bottom_margin,
            _ => sh as i32 - height - m.dock_bottom_margin,
        };
        let mut anchor_top = card_top;
        let icon_cx = match icon {
            Some(idx) => {
                let mg = self.margin();
                let sz = self.display_size(idx);
                let bounce = self.items.get(idx).map(|it| self.bounce_offset(it)).unwrap_or(0);
                let protrude = (dock_icon_top(height, mg, self.base_icon(), sz, m.dock_dot_row_height)
                    - bounce).min(0);
                anchor_top = match self.pos() {
                    "top" | "left" => card_top - protrude,
                    _ => card_top + protrude,
                };
                self.item_center_root(idx)
            }
            None => click_x,
        };
        let (card_w, card_h) = self.menu.card_size(&self.conn, &items);
        let gap = m.spacing_sm.max(0);
        let edge = m.spacing_xs;
        let (x, y) = match self.pos() {
            "top" => ((icon_cx - card_w / 2).clamp(edge, (sw as i32 - card_w - edge).max(edge)),
                      (anchor_top + gap).clamp(edge, (sh as i32 - card_h - edge).max(edge))),
            "left" => ((anchor_top + gap).clamp(edge, (sw as i32 - card_w - edge).max(edge)),
                       (icon_cx - card_h / 2).clamp(edge, (sh as i32 - card_h - edge).max(edge))),
            "right" => ((anchor_top - gap - card_w).clamp(edge, (sw as i32 - card_w - edge).max(edge)),
                        (icon_cx - card_h / 2).clamp(edge, (sh as i32 - card_h - edge).max(edge))),
            _ => dock_menu_origin(
                icon_cx, anchor_top, card_w, card_h, m.spacing_sm,
                sw as i32, sh as i32, m.spacing_xs,
            ),
        };
        println!(
            "DOCK_MENU_ANCHOR icon_cx={} card_top={} anchor_top={} menu={}x{}+{}+{} gap={}",
            icon_cx, card_top, anchor_top, card_w, card_h, x, y, anchor_top - (y + card_h)
        );
        self.menu.open(&self.conn, x, y, items);
    }

    /// Item I1: right-click menu for a Dock item. Every entry
    /// acts: Open launches/activates; Options ▸ Keep in Dock
    /// toggles the pin in dock.toml (persisted via save_cfg);
    /// Quit terminates the running app's process (its
    /// _NET_WM_PID), falling back to a WM close.
    fn open_item_menu(&mut self, idx: usize, root_x: i32, _root_y: i32) {
        let Some(item) = self.items.get(idx).cloned() else { return };
        if item.separator {
            return;
        }
        if let Some(path) = &item.file {
            let _ = path;
            self.menu_item = Some((item.id.clone(), item.file.clone()));
            self.open_menu_above(Some(idx), root_x, vec![
                markhor_appkit::MenuItem::new("Open", "open"),
                markhor_appkit::MenuItem::new("Remove from Dock", "remove-file"),
            ]);
            println!("DOCK_MENU_OPEN file={}", item.id);
            return;
        }
        let mut items = vec![markhor_appkit::MenuItem::new("Open", "open")];
        let is_special = item.action.is_some();
        if !is_special && item.exec.is_some() {
            let pinned = self.cfg.pinned.iter().any(|p| p == &item.id);
            let keep = if pinned {
                markhor_appkit::MenuItem::checked("Keep in Dock", "unpin", true)
            } else {
                markhor_appkit::MenuItem::new("Keep in Dock", "pin")
            };
            items.push(markhor_appkit::MenuItem::submenu("Options", vec![keep]));
        }
        if item.action.as_deref() == Some("trash") {
            let (files, _) = trash_counts();
            items.push(markhor_appkit::MenuItem::disabled(
                &format!("{} in Trash", markhor_core::count_noun(files as u64, "item", "items")), "trash-count"));
            if files > 0 {
                items.push(markhor_appkit::MenuItem::new("Empty Trash", "empty-trash"));
            }
        }
        // Batch 5 App Exposé + window list for running apps.
        if item.running {
            let wins = self.app_windows(&item);
            if wins.len() > 1 {
                items.push(markhor_appkit::MenuItem::new("Show All Windows", "app-expose"));
            }
            if !wins.is_empty() {
                let subs: Vec<markhor_appkit::MenuItem> = wins.iter().map(|w| {
                    let title = markhor_x11::get_text_property(&self.conn, *w, AtomEnum::WM_NAME.into(), &self.atoms)
                        .unwrap_or_else(|| item.label.clone());
                    markhor_appkit::MenuItem::new(&title, &format!("win:{}", w))
                }).collect();
                items.push(markhor_appkit::MenuItem::submenu("Windows", subs));
            }
        }
        if item.running && item.running_win.is_some() {
            items.push(markhor_appkit::MenuItem::separator());
            items.push(markhor_appkit::MenuItem::new("Quit", "quit"));
            // §5.3/§6.1: Force Quit for a wedged app — kills
            // the process group, stated plainly next to the
            // polite Quit (which stays WM_DELETE-only).
            items.push(markhor_appkit::MenuItem::new("Force Quit", "force-quit"));
        }
        self.menu_item = Some((item.id.clone(), item.file.clone()));
        // Anchored directly above the icon (2026-12-19: the
        // fixed click_y-190 estimate floated short menus
        // ~100 px above the Dock, owner screenshot).
        self.open_menu_above(Some(idx), root_x, items);
        println!("DOCK_MENU_OPEN item={}", item.id);
    }

    /// Item P7: the Dock's own menu (right-click on empty Dock
    /// area): settings + the two toggles owners reach for.
    fn open_dock_menu(&mut self, root_x: i32, _root_y: i32) {
        self.menu_item = None;
        let items = vec![
            markhor_appkit::MenuItem::new("Dock Settings…", "dock-settings"),
            markhor_appkit::MenuItem::separator(),
            markhor_appkit::MenuItem::checked("Magnification", "toggle-magnification", self.cfg.magnification),
            markhor_appkit::MenuItem::checked("Auto-hide", "toggle-autohide", self.cfg.autohide),
            markhor_appkit::MenuItem::checked("Running Indicators", "toggle-indicators", self.cfg.show_indicators),
        ];
        self.open_menu_above(None, root_x, items);
        println!("DOCK_MENU_OPEN dock");
    }

    /// Batch 5 stack popup: newest Downloads entries first
    /// (max 8), then Open Folder. A list popup, honestly not
    /// the macOS fan/grid animation.
    fn open_stack(&mut self, idx: usize) {
        let downloads = markhor_core::home_dir().join("Downloads");
        let entries = stack_entries(&downloads, 8);
        let mut items: Vec<markhor_appkit::MenuItem> = entries.iter()
            .map(|p| markhor_appkit::MenuItem::new(
                &p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                &format!("stack-open:{}", p.to_string_lossy())))
            .collect();
        if items.is_empty() {
            items.push(markhor_appkit::MenuItem::disabled("No downloads yet", "stack-none"));
        }
        items.push(markhor_appkit::MenuItem::separator());
        items.push(markhor_appkit::MenuItem::new("Open Downloads Folder", "stack-folder"));
        self.menu_item = self.items.get(idx)
            .map(|it| (it.id.clone(), it.file.clone()));
        let cx = self.item_center_root(idx);
        self.open_menu_above(Some(idx), cx, items);
        println!("DOCK_STACK_OPEN entries={}", entries.len());
    }

    fn menu_item_index(&self) -> Option<usize> {
        let key = self.menu_item.as_ref()?;
        let keys: Vec<(String, Option<String>)> = self.items.iter()
            .map(|it| (it.id.clone(), it.file.clone())).collect();
        resolve_menu_index(&keys, key)
    }

    fn menu_action(&mut self, action: &str) {
        // Item P7: Dock-level actions need no item.
        match action {
            "dock-settings" => {
                markhor_core::apps::launch(&["markhor-settings".into(), "--page".into(), "desktop-dock".into()]);
                return;
            }
            "toggle-magnification" => {
                self.cfg.magnification = !self.cfg.magnification;
                save_cfg(&self.cfg);
                println!("DOCK_MAGNIFICATION {}", self.cfg.magnification);
                self.draw();
                return;
            }
            "toggle-autohide" => {
                self.cfg.autohide = !self.cfg.autohide;
                save_cfg(&self.cfg);
                println!("DOCK_AUTOHIDE {}", self.cfg.autohide);
                if self.hidden {
                    self.set_hidden(false, "autohide-toggled");
                } else {
                    self.draw();
                }
                return;
            }
            "toggle-indicators" => {
                self.cfg.show_indicators = !self.cfg.show_indicators;
                save_cfg(&self.cfg);
                println!("DOCK_INDICATORS {}", self.cfg.show_indicators);
                self.draw();
                return;
            }
            "stack-folder" => {
                let downloads = markhor_core::home_dir().join("Downloads");
                if !markhor_core::apps::launch(&[
                    "markhor-files".to_string(),
                    downloads.to_string_lossy().to_string(),
                ]) {
                    markhor_appkit::notify("Markhor", "Could not open Downloads",
                        "markhor-files failed to start", "dialog-error");
                }
                return;
            }
            _ if action.starts_with("stack-open:") => {
                let path = &action["stack-open:".len()..];
                if markhor_core::apps::launch(&["xdg-open".to_string(), path.to_string()]) {
                    println!("DOCK_STACK_OPEN_FILE {}", path);
                }
                return;
            }
            _ if action.starts_with("win:") => {
                if let Ok(w) = action[4..].parse::<u32>() {
                    let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "activate", "window": w}));
                }
                return;
            }
            "app-expose" => {
                if let Some(idx) = self.menu_item_index() {
                    if let Some(item) = self.items.get(idx).cloned() {
                        if let Some(w) = self.app_windows(&item).first().copied() {
                            let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "app-expose", "window": w}));
                            println!("DOCK_APP_EXPOSE item={}", item.id);
                        }
                    }
                }
                return;
            }
            "remove-file" => {
                if let Some(idx) = self.menu_item_index() {
                    if let Some(item) = self.items.get(idx).cloned() {
                        if let Some(path) = &item.file {
                            self.cfg.files.retain(|f| f != path);
                            save_cfg(&self.cfg);
                            println!("DOCK_FILE_UNPINNED {}", path);
                        }
                    }
                }
                self.rebuild_items();
                self.draw();
                return;
            }
            _ => {}
        }
        let Some(idx) = self.menu_item_index() else { return };
        let Some(item) = self.items.get(idx).cloned() else { return };
        match action {
            "open" => self.activate_or_launch(idx, false),
            "pin" => {
                if !self.cfg.pinned.iter().any(|p| p == &item.id) {
                    self.cfg.pinned.push(item.id.clone());
                    save_cfg(&self.cfg);
                    println!("DOCK_PINNED id={}", item.id);
                }
                self.rebuild_items();
                self.draw();
            }
            "unpin" => {
                self.cfg.pinned.retain(|p| p != &item.id);
                save_cfg(&self.cfg);
                println!("DOCK_UNPINNED id={}", item.id);
                self.rebuild_items();
                self.draw();
            }
            "quit" => {
                // S4-021: WM_DELETE first, NEVER SIGTERM. The old
                // path kill -TERM'd any foreign app with
                // _NET_WM_PID, so unsaved work died with no save
                // prompt (live-proven with Mousepad). The WM's
                // close sends WM_DELETE_WINDOW to every window
                // of the app, so the app itself decides (prompt,
                // cancel, or exit). No force-kill fallback here:
                // a hung app is Force Quit territory, not a
                // silent SIGTERM behind a plain Quit.
                let wins = self.app_windows(&item);
                for w in &wins {
                    let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "close", "window": w}));
                }
                println!("DOCK_QUIT wm-delete windows={} item={}", wins.len(), item.id);
                self.draw();
            }
            "force-quit" => {
                // §5.3: actually kill the process group.
                // _NET_WM_PID per window -> /proc pgid ->
                // SIGKILL to -pgid, guarded so init / the
                // Dock / the Dock's own group can never be
                // the target. No PID published = honest log,
                // no guess-kill by name.
                let self_pid = std::process::id() as i32;
                let self_pgid = std::fs::read_to_string("/proc/self/stat")
                    .ok().and_then(|t| parse_proc_stat_pgid(&t)).unwrap_or(-1);
                let pid_atom = self.conn.intern_atom(false, b"_NET_WM_PID")
                    .ok().and_then(|c| c.reply().ok()).map(|r| r.atom);
                let mut killed = 0usize;
                if let Some(atom) = pid_atom {
                    for w in self.app_windows(&item) {
                        let pid = markhor_x11::get_cardinals(&self.conn, w, atom)
                            .first().copied().unwrap_or(0) as i32;
                        let pgid = std::fs::read_to_string(format!("/proc/{}/stat", pid))
                            .ok().and_then(|t| parse_proc_stat_pgid(&t)).unwrap_or(-1);
                        if let Some(g) = force_quit_pgid(pid, pgid, self_pid, self_pgid) {
                            let ok = std::process::Command::new("kill")
                                .args(["-KILL", &format!("-{}", g)])
                                .spawn().is_ok();
                            println!("DOCK_FORCE_QUIT item={} pid={} pgid={} sent={}",
                                     item.id, pid, g, ok);
                            if ok { killed += 1; }
                        } else {
                            println!("DOCK_FORCE_QUIT_REFUSED item={} pid={} pgid={}",
                                     item.id, pid, pgid);
                        }
                    }
                }
                markhor_core::log("markhor-dock",
                    &format!("DOCK_FORCE_QUIT item={} groups={}", item.id, killed));
                self.draw();
            }
            "empty-trash" => {
                let n = empty_trash();
                println!("DOCK_EMPTY_TRASH removed={}", n);
                markhor_core::play_ui_sound("trash");
                self.rebuild_items();
                self.draw();
            }
            _ => {}
        }
    }

    /// v0.1.4: macOS launch bounce — starts on a real launch
    /// (not activation), ends when the app is running or at
    /// the cap in step_animation.
    fn start_bounce(&mut self, id: &str) {
        // Instant feedback (2026-12-30 owner (1)): the
        // launching state is set on the click itself and
        // drawn THIS frame — bounce when motion is on, an
        // accent indicator dot always — never after the
        // app's first window (seconds later on a slow box).
        let m = &self.theme.metrics;
        self.bounce = Some((id.to_string(), std::time::Instant::now()));
        self.dirty = true;
        println!("DOCK_LAUNCHING id={} bounce={} period_ms={}",
                 id, m.dock_bounce && m.animations_on(),
                 m.scaled_ms(m.dock_bounce_ms));
        self.draw();
    }

    fn is_launching(&self, item: &DockItem) -> bool {
        self.bounce.as_ref().map(|(id, _)| id == &item.id).unwrap_or(false)
    }

    /// Every client window belonging to a Dock item (by the
    /// same identity rule rebuild_items uses), falling back to
    /// the recorded running window.
    fn app_windows(&self, item: &DockItem) -> Vec<Window> {
        let clients = markhor_x11::get_cardinals(&self.conn, self.root, self.atoms.net_client_list);
        let mut wins: Vec<Window> = clients.into_iter().filter(|w| {
            let (instance, class) = markhor_x11::window_class(&self.conn, *w);
            (!class.is_empty() && item_matches(item, &class))
                || (!instance.is_empty() && item_matches(item, &instance))
        }).collect();
        if wins.is_empty() {
            if let Some(w) = item.running_win {
                wins.push(w);
            }
        }
        wins
    }

    /// S4-016: is this item drag-reorderable, and which item
    /// indices form its section? Pinned apps reorder among
    /// pinned apps, pinned files among files; running-unpinned,
    /// recents, separators and Trash stay put (macOS).
    fn drag_section(&self, id: &str) -> Option<Vec<usize>> {
        let item = self.items.iter().find(|i| i.id == id)?;
        if item.file.is_some() {
            Some(self.items.iter().enumerate().filter(|(_, i)| i.file.is_some()).map(|(i, _)| i).collect())
        } else if self.cfg.pinned.iter().any(|p| p == id) {
            Some(self.items.iter().enumerate()
                .filter(|(_, i)| self.cfg.pinned.iter().any(|p| p == &i.id))
                .map(|(i, _)| i).collect())
        } else {
            None
        }
    }

    /// S4-016: live drag step — swap the dragged icon to the
    /// slot the pointer is over, inside its section only.
    /// `bar_x` is bar coordinates (same space as hits).
    fn drag_to(&mut self, id: &str, bar_x: i32) {
        let Some(section) = self.drag_section(id) else { return };
        let Some(cur) = self.items.iter().position(|i| i.id == id) else { return };
        if section.len() < 2 {
            return;
        }
        // Desired section slot = how many OTHER section icons
        // have their centre left of the pointer.
        let mut slot = 0usize;
        for &i in &section {
            if i == cur {
                continue;
            }
            if let Some((hx, hw, _)) = self.hits.iter().find(|(_, _, h)| *h == i) {
                if hx + hw / 2 < bar_x {
                    slot += 1;
                }
            }
        }
        let target = section[slot.min(section.len() - 1)];
        if target != cur {
            reorder_move(&mut self.items, cur, target);
            if self.anim_sizes.len() == self.items.len() {
                reorder_move(&mut self.anim_sizes, cur, target);
            }
            if self.anim_vel.len() == self.items.len() {
                reorder_move(&mut self.anim_vel, cur, target);
            }
            println!("DOCK_DRAG_REORDER id={} {}->{}", id, cur, target);
            self.draw(); // hits follow the swap immediately
        }
    }

    /// S4-016: persist the dragged order to dock.toml.
    fn persist_order(&mut self) {
        let pinned: Vec<String> = self.items.iter()
            .filter(|i| self.cfg.pinned.iter().any(|p| p == &i.id))
            .map(|i| i.id.clone()).collect();
        self.cfg.pinned = merge_order(&self.cfg.pinned.clone(), &pinned);
        let files: Vec<String> = self.items.iter().filter_map(|i| i.file.clone()).collect();
        self.cfg.files = merge_order(&self.cfg.files.clone(), &files);
        save_cfg(&self.cfg);
        println!("DOCK_REORDER_PERSISTED pinned={:?} files={:?}", self.cfg.pinned, self.cfg.files);
    }

    /// S4-017/018: XDND drop target. Accepts text/uri-list /
    /// gnome-copied-files from Minder, GTK/Qt file managers,
    /// etc. Action is always LINK in spirit — reported as Copy
    /// so no source ever deletes originals (a pin is a
    /// reference, never a move). .desktop drops pin the app,
    /// files/folders pin right of the separator.
    fn handle_xdnd(&mut self, event: &Event) -> bool {
        use markhor_appkit::xdnd::{self, Action as XAction};
        let atoms = self.xdnd;
        match event {
            Event::ClientMessage(e) if e.type_ == atoms.enter => {
                let data = e.data.as_data32();
                let version = match data[1] >> 24 { 0 => 1, v => v.min(xdnd::XDND_VERSION) };
                let types = xdnd::enter_types(&self.conn, &atoms, data[0], &data);
                if atoms.choose_type(&types).is_some() {
                    self.xdnd_hover = Some((data[0], version, types));
                    self.dirty = true;
                }
                println!("DOCK_XDND_ENTER source={:#x} accept={}", data[0], self.xdnd_hover.is_some());
                true
            }
            Event::ClientMessage(e) if e.type_ == atoms.position => {
                let data = e.data.as_data32();
                let accept = self.xdnd_hover.as_ref().map(|h| h.0 == data[0]).unwrap_or(false);
                // Copy, never Move: the source must not delete.
                xdnd::send_status(&self.conn, &atoms, self.win, data[0], accept, XAction::Copy);
                true
            }
            Event::ClientMessage(e) if e.type_ == atoms.leave => {
                self.xdnd_hover = None;
                self.dirty = true;
                true
            }
            Event::ClientMessage(e) if e.type_ == atoms.drop => {
                let data = e.data.as_data32();
                let (source, time) = (data[0], data[2]);
                match self.xdnd_hover.take().filter(|h| h.0 == source) {
                    Some((_, version, types)) => {
                        self.dirty = true;
                        if let Some(chosen) = atoms.choose_type(&types) {
                            self.xdnd_pending = Some((source, version, chosen,
                                std::time::Instant::now() + std::time::Duration::from_secs(10)));
                            let _ = self.conn.convert_selection(self.win, atoms.selection, chosen, atoms.selection, time);
                            let _ = self.conn.flush();
                        } else {
                            xdnd::send_finished(&self.conn, &atoms, self.win, source, version, false, XAction::Copy);
                        }
                    }
                    None => xdnd::send_finished(&self.conn, &atoms, self.win, source, xdnd::XDND_VERSION, false, XAction::Copy),
                }
                true
            }
            Event::SelectionNotify(e) if self.xdnd_pending.is_some() && e.selection == atoms.selection => {
                let (source, version, chosen, _) = self.xdnd_pending.take().unwrap();
                let mut pinned = 0usize;
                if e.property != 0 {
                    if let Ok(cookie) = self.conn.get_property(true, self.win, atoms.selection, AtomEnum::ANY, 0, 1 << 20) {
                        if let Ok(reply) = cookie.reply() {
                            let text = String::from_utf8_lossy(&reply.value).to_string();
                            let paths = if chosen == atoms.gnome_copied_files {
                                xdnd::parse_gnome(&text).map(|(_, p)| p).unwrap_or_default()
                            } else {
                                xdnd::parse_uri_list(&text)
                            };
                            let known: Vec<String> = markhor_core::apps::scan().iter().map(|a| a.id.clone()).collect();
                            for path in &paths {
                                match classify_drop(path, &known) {
                                    Some(DropPin::App(id)) if !self.cfg.pinned.contains(&id) => {
                                        self.cfg.pinned.push(id.clone());
                                        pinned += 1;
                                        println!("DOCK_XDND_PINNED app={}", id);
                                    }
                                    Some(DropPin::File(f)) if !self.cfg.files.contains(&f) => {
                                        self.cfg.files.push(f.clone());
                                        pinned += 1;
                                        println!("DOCK_XDND_PINNED file={}", f);
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
                if pinned > 0 {
                    save_cfg(&self.cfg);
                    self.rebuild_items();
                }
                self.draw();
                xdnd::send_finished(&self.conn, &atoms, self.win, source, version, pinned > 0, XAction::Copy);
                println!("DOCK_XDND_FINISHED success={} pinned={}", pinned > 0, pinned);
                true
            }
            _ => false,
        }
    }

    /// `toggle` = a direct left click on the icon (2026-12-19:
    /// focused app minimises, minimised restores, inactive
    /// focuses). The context menu's Open passes false and
    /// always activates.
    /// R5: enter keyboard mode (Ctrl+F3 / IPC focus).
    /// Reveals an autohidden Dock, grabs the keyboard,
    /// focuses the running app if any else the first item,
    /// and shows its label immediately (no hover delay —
    /// the label IS the focus readout).
    fn kb_enter(&mut self) {
        if self.launchpad_hidden || self.lock_hidden || self.items.is_empty() {
            return;
        }
        if self.kb_focus.is_none() {
            self.kb_prev_focus = self.conn.get_input_focus().ok()
                .and_then(|c| c.reply().ok()).map(|r| r.focus)
                .filter(|f| *f != 0 && *f != self.root && *f != self.win);
        }
        if self.hidden {
            self.set_hidden(false, "keyboard-focus");
        }
        let seps: Vec<bool> = self.items.iter().map(|i| i.separator).collect();
        let active = markhor_x11::get_cardinals(&self.conn, self.root, self.atoms.net_active_window)
            .first().copied();
        let start = self.items.iter().position(|i| !i.separator
                && i.running_win.is_some() && i.running_win == active)
            .or_else(|| kb_step(&seps, None, 1));
        self.kb_focus = start;
        self.kb_type.0.clear();
        if self.keymap.is_none() {
            self.keymap = markhor_appkit::Keymap::load(&self.conn);
        }
        // The WM's passive Ctrl+F3 grab is still active
        // until the key is released, so the first attempt
        // legitimately fails AlreadyGrabbed (measured in
        // the R5 Xvfb proof); retry like the launcher.
        let mut grabbed = false;
        for attempt in 0..10 {
            grabbed = self.conn.grab_keyboard(false, self.win, Time::CURRENT_TIME,
                GrabMode::ASYNC, GrabMode::ASYNC)
                .ok().and_then(|c| c.reply().ok())
                .map(|r| r.status == GrabStatus::SUCCESS).unwrap_or(false);
            if grabbed || attempt == 9 { break; }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        if !grabbed {
            // Another surface holds the keyboard (lock,
            // launcher): do not strand kb_focus with no keys.
            self.kb_focus = None;
            self.kb_prev_focus = None;
            println!("DOCK_KB_FOCUS refused=grab");
            return;
        }
        self.dirty = true;
        self.draw();
        self.kb_show_label();
        println!("DOCK_KB_FOCUS idx={:?} item={}", self.kb_focus,
            self.kb_focus.and_then(|i| self.items.get(i)).map(|i| i.label.as_str()).unwrap_or(""));
        let _ = self.conn.flush();
    }

    fn kb_show_label(&mut self) {
        if let Some(idx) = self.kb_focus {
            if let Some(item) = self.items.get(idx).filter(|i| !i.separator) {
                let (label, cx) = (item.label.clone(), self.item_center_root(idx));
                self.show_label(&label, cx);
            }
        }
    }

    /// Leave keyboard mode; `restore` hands focus back to
    /// the window that had it (Esc), otherwise the action
    /// being launched/activated takes focus itself.
    fn kb_exit(&mut self, restore: bool) {
        if self.kb_focus.take().is_none() {
            return;
        }
        let _ = self.conn.ungrab_keyboard(Time::CURRENT_TIME);
        self.hide_label();
        self.label_pending = None;
        if restore {
            if let Some(f) = self.kb_prev_focus.take() {
                let _ = self.conn.set_input_focus(InputFocus::PARENT, f, Time::CURRENT_TIME);
            }
        } else {
            self.kb_prev_focus = None;
        }
        self.dirty = true;
        self.draw();
        let _ = self.conn.flush();
        println!("DOCK_KB_EXIT restore={}", restore);
    }

    fn kb_move(&mut self, delta: i32) {
        let seps: Vec<bool> = self.items.iter().map(|i| i.separator).collect();
        if let Some(next) = kb_step(&seps, self.kb_focus, delta) {
            self.kb_focus = Some(next);
            self.dirty = true;
            self.draw();
            self.kb_show_label();
            println!("DOCK_KB_MOVE idx={} item={}", next,
                self.items.get(next).map(|i| i.label.as_str()).unwrap_or(""));
        }
    }

    /// One key in keyboard mode. Arrows follow the bar axis
    /// (both pairs work on any edge), Home/End jump,
    /// type-ahead by label, Enter/Space activate (never
    /// minimise — that is the click-toggle), Menu/Shift+F10
    /// opens the item menu, Esc/Tab leave.
    fn kb_key(&mut self, detail: u8, state: u16) {
        use markhor_appkit::Key;
        let key = match &self.keymap {
            Some(km) => km.decode(detail, state),
            None => markhor_appkit::decode_key(detail, state),
        };
        // Shift+F10 (evdev 76) is the Menu-key peer.
        if detail == 76 && state & 1 != 0 {
            if let Some(idx) = self.kb_focus {
                let cx = self.item_center_root(idx);
                self.kb_exit(true);
                self.open_item_menu(idx, cx, 0);
            }
            return;
        }
        match key {
            Some(Key::Escape | Key::Tab) => self.kb_exit(true),
            Some(Key::Left | Key::Up) => self.kb_move(-1),
            Some(Key::Right | Key::Down) => self.kb_move(1),
            Some(Key::Home) => {
                let seps: Vec<bool> = self.items.iter().map(|i| i.separator).collect();
                self.kb_focus = kb_step(&seps, None, 1);
                self.dirty = true; self.draw(); self.kb_show_label();
            }
            Some(Key::End) => {
                let seps: Vec<bool> = self.items.iter().map(|i| i.separator).collect();
                self.kb_focus = kb_step(&seps, None, -1);
                self.dirty = true; self.draw(); self.kb_show_label();
            }
            Some(Key::Enter) | Some(Key::Char(' ')) => {
                if let Some(idx) = self.kb_focus {
                    self.kb_exit(true);
                    self.activate_or_launch(idx, false);
                }
            }
            Some(Key::Menu) => {
                if let Some(idx) = self.kb_focus {
                    let cx = self.item_center_root(idx);
                    self.kb_exit(true);
                    self.open_item_menu(idx, cx, 0);
                }
            }
            Some(Key::Char(c)) if c.is_alphanumeric() => {
                if self.kb_type.1.elapsed() > std::time::Duration::from_millis(800) {
                    self.kb_type.0.clear();
                }
                self.kb_type.0.push(c);
                self.kb_type.1 = std::time::Instant::now();
                let rows: Vec<(&str, bool)> = self.items.iter()
                    .map(|i| (i.label.as_str(), !i.separator)).collect();
                let from = if self.kb_type.0.chars().count() == 1 {
                    self.kb_focus.map(|i| i as i32 + 1).unwrap_or(0)
                } else { 0 };
                let idx = markhor_appkit::menu_type_ahead(&rows, &self.kb_type.0.clone(), from);
                if idx >= 0 {
                    self.kb_focus = Some(idx as usize);
                    self.dirty = true; self.draw(); self.kb_show_label();
                    println!("DOCK_KB_TYPEAHEAD query={:?} idx={}", self.kb_type.0, idx);
                }
            }
            _ => {}
        }
    }

    fn activate_or_launch(&mut self, idx: usize, toggle: bool) {
        let Some(item) = self.items.get(idx).cloned() else { return };
        if let Some(path) = &item.file {
            // Item P5b: pinned files open with the system handler.
            if markhor_core::apps::launch(&["xdg-open".to_string(), path.clone()]) {
                println!("DOCK_FILE_OPEN {}", path);
            } else {
                markhor_appkit::notify("Markhor", "Could not open file", path, "dialog-error");
            }
            return;
        }
        match item.action.as_deref() {
            Some("launchpad") => {
                let _ = markhor_ipc::call("launcher", &serde_json::json!({"cmd": "launchpad"}));
                return;
            }
            Some("stack") => {
                self.open_stack(idx);
                return;
            }
            _ => {}
        }
        if let Some(w) = item.running_win {
            // Live EWMH state at click time, never a cached
            // flag: focus/minimise also change from the
            // titlebar, Mission Deck and the app itself.
            let active = markhor_x11::get_cardinals(&self.conn, self.root, self.atoms.net_active_window)
                .first().copied() == Some(w);
            let minimised = markhor_x11::get_cardinals(&self.conn, w, self.atoms.net_wm_state)
                .contains(&self.atoms.net_wm_state_hidden);
            let current = markhor_x11::get_cardinals(&self.conn, self.root, self.atoms.net_current_desktop)
                .first().copied();
            let desktop = markhor_x11::get_cardinals(&self.conn, w, self.atoms.net_wm_desktop)
                .first().copied();
            let on_current = match (current, desktop) {
                (Some(c), Some(d)) => d == c || d == 0xFFFF_FFFF,
                _ => true,
            };
            let action = if toggle {
                dock_click_action(active, minimised, on_current)
            } else if minimised {
                DockClick::Restore
            } else {
                DockClick::Activate
            };
            println!(
                "DOCK_TOGGLE item={} win={:#x} action={:?} active={} minimised={} on_current={}",
                item.id, w, action, active, minimised, on_current
            );
            markhor_core::log("markhor-dock", &format!("DOCK_TOGGLE item={} action={:?}", item.id, action));
            match action {
                DockClick::Minimise => {
                    let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "minimise", "window": w}));
                }
                DockClick::Activate | DockClick::Restore => {
                    // An app on another Place: go to it first,
                    // or focus() raises an unmapped frame and
                    // the click looks dead.
                    if !on_current {
                        if let Some(d) = desktop {
                            let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "space", "index": d}));
                        }
                    }
                    // WM activate = focus(), which un-minimises
                    // (with its restore animation), raises and
                    // takes input focus.
                    let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "activate", "window": w}));
                }
            }
        } else if let Some(entry) = &item.entry {
            self.start_bounce(&item.id);
            // Item N3: full entry launch (Terminal=, TryExec=,
            // field codes, failure notification) — never silent.
            // Recents record only a launch that spawned.
            if markhor_core::apps::launch_entry(entry, &[], &[], "markhor-dock").is_ok() {
                markhor_core::apps::record_recent(entry);
            } else {
                self.bounce = None;
                self.dirty = true;
            }
        } else if let Some(exec) = &item.exec {
            self.start_bounce(&item.id);
            // Special pins carry a raw argv: record the launch
            // for the recents section and report failures too.
            markhor_core::apps::record_recent(&markhor_core::apps::AppEntry::simple(
                &item.id,
                &item.label,
                exec.clone(),
                &item.icon,
                &item.categories,
            ));
            if !markhor_core::apps::launch(exec) {
                // Failed launch: stop bouncing at once
                // (the entry branch already did; this one
                // bounced to the cap over the error toast).
                self.bounce = None;
                self.dirty = true;
                self.draw();
                markhor_core::log("markhor-dock", &format!("LAUNCH_FAIL app={} exec={:?}", item.label, exec));
                let why = if exec.first().map(|b| !markhor_core::apps::exe_exists(b)).unwrap_or(false) {
                    format!("{} is not installed on this system", exec[0])
                } else {
                    "the command failed to start".to_string()
                };
                markhor_appkit::notify("Markhor", &format!("Could not open {}", item.label), &why, "dialog-error");
            }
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
            markhor_core::log("markhor-dock", &format!("connect failed: {}", e));
            std::process::exit(1);
        }
    };
    let root = markhor_x11::root(&conn, screen);
    markhor_x11::wait_comp_decision(&conn, root); // 0.1.1 depth pick
    let atoms = markhor_x11::Atoms::load(&conn).expect("atoms");
    let (visual, colormap) = markhor_x11::argb_visual(&conn, screen).expect("ARGB visual");
    let theme = LiveTheme::new();
    let cfg = load_cfg(theme.metrics.dock_icon_size);
    let win = markhor_x11::create_argb_window(
        &conn,
        screen,
        root,
        0,
        0,
        400,
        80,
        visual,
        colormap,
        EventMask::BUTTON_PRESS
            | EventMask::BUTTON_RELEASE
            | EventMask::POINTER_MOTION
            | EventMask::ENTER_WINDOW
            | EventMask::LEAVE_WINDOW
            | EventMask::KEY_PRESS
            | EventMask::EXPOSURE,
        true,
    )
    .expect("dock window");
    let _ = conn.change_property32(PropMode::REPLACE, win, atoms.net_wm_window_type, AtomEnum::ATOM, &[atoms.net_wm_window_type_dock]);
    // Item P3: the Dock lives ABOVE client windows — without
    // this, a maximised app covers the auto-hide reveal even
    // though the pointer polling fires correctly.
    let _ = conn.change_property32(PropMode::REPLACE, win, atoms.net_wm_state, AtomEnum::ATOM, &[atoms.net_wm_state_above]);
    markhor_x11::set_str_property(&conn, win, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), "markhor-dock");
    // 0.1.1: NOT mapped yet. The window used to map at
    // 400x80+0+0 unshaped, then configure+shape in the first
    // draw — on older Xorg the black background fill in the
    // corners was never undone (real-server black corners).
    // First draw configures and shapes it unmapped; only
    // then does it map (below).
    let _ = conn.change_window_attributes(root, &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE));
    conn.flush().unwrap();

    let launchpad_atom = conn
        .intern_atom(false, LAUNCHPAD_OPEN_ATOM)
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|r| r.atom)
        .unwrap_or(0);
    let intern = |name: &[u8]| conn.intern_atom(false, name).ok()
        .and_then(|c| c.reply().ok()).map(|r| r.atom).unwrap_or(0);
    let type_atoms: Vec<(Atom, &'static str)> = [
        (atoms.net_wm_window_type_normal, "NORMAL"),
        (atoms.net_wm_window_type_dialog, "DIALOG"),
        (atoms.net_wm_window_type_dock, "DOCK"),
        (atoms.net_wm_window_type_desktop, "DESKTOP"),
        (atoms.net_wm_window_type_notification, "NOTIFICATION"),
        (intern(b"_NET_WM_WINDOW_TYPE_UTILITY"), "UTILITY"),
        (intern(b"_NET_WM_WINDOW_TYPE_SPLASH"), "SPLASH"),
        (intern(b"_NET_WM_WINDOW_TYPE_TOOLBAR"), "TOOLBAR"),
        (intern(b"_NET_WM_WINDOW_TYPE_MENU"), "MENU"),
        (intern(b"_NET_WM_WINDOW_TYPE_DROPDOWN_MENU"), "DROPDOWN_MENU"),
        (intern(b"_NET_WM_WINDOW_TYPE_POPUP_MENU"), "POPUP_MENU"),
        (intern(b"_NET_WM_WINDOW_TYPE_TOOLTIP"), "TOOLTIP"),
        (intern(b"_NET_WM_WINDOW_TYPE_COMBO"), "COMBO"),
        (intern(b"_NET_WM_WINDOW_TYPE_DND"), "DND"),
    ].into_iter().filter(|(a, _)| *a != 0).collect();
    let role_atom = intern(b"WM_WINDOW_ROLE");
    let cursor_name = theme.theme.cursor_theme.clone();
    let menu = markhor_appkit::context_menu(&conn, screen);
    let win_depth = markhor_x11::geometry(&conn, win).map(|g| g.depth).unwrap_or(24);
    let xdnd_atoms = markhor_appkit::xdnd::Atoms::load(&conn);
    // S4-017/018: the Dock is an XDND drop target.
    markhor_appkit::xdnd::set_aware(&conn, win, &xdnd_atoms);
    let mut dock = Dock {
        conn,
        screen,
        root,
        atoms,
        win,
        visual,
        colormap,
        icons: markhor_render::IconCache::new(&theme.theme.icon_theme.clone()),
        cursors: markhor_x11::CursorTheme::load(&cursor_name),
        theme,
        cfg,
        items: Vec::new(),
        menu,
        menu_item: None,
        hits: Vec::new(),
        pointer_x: -1,
        hover: -1,
        label_win: None,
        label_scene: markhor_render::scene::Scene::new(),
        label_shown: false, label_anim: None,
        label_pending: None,
        published_centres: String::new(),
        published_rects: String::new(),
        centres_sig: 0,
            animating_frame: false,
        geom_log: String::new(),
        drag_resize: None,
        shape_key: (0, 0, 0, 0, 0, Vec::new()),
        shape_b_key: (0, 0, 0, 0, 0, false, 0, Vec::new()),
        backdrop_stale: true,
        hidden: false,
        launchpad_hidden: false,
        lock_hidden: false,
        lock_check_at: std::time::Instant::now(),
        lock_children: Vec::new(),
        lock_candidates: Vec::new(),
        launchpad_atom,
        type_atoms,
        role_atom,
        lp_check_at: std::time::Instant::now(),
        scene: markhor_render::scene::Scene::new(),
        perf_start: std::time::Instant::now(),
        perf_out: std::env::var_os("MARKHOR_DOCK_PERF").and_then(|p| {
            std::fs::OpenOptions::new().create(true).append(true).open(p).ok()
                .map(std::io::BufWriter::new)
        }),
        perf_lines: 0,
        perf_motion: 0,
        perf_expose: 0,
        perf_motion_xtime: 0,
        anim_sizes: Vec::new(),
        anim_vel: Vec::new(),
        slide: 0.0,
        bounce: None,
        dirty: false,
        pointer_root_x: -1,
        bar_bx: 0,
        last_configure: (i32::MIN, 0, 0, 0, false),
        last_strut: None,
        win_depth,
        last_client_list: Vec::new(),
        press: None,
        trash_n: trash_counts().0,
        trash_check_at: std::time::Instant::now(),
        trash_rx: None,
        xdnd: xdnd_atoms,
        xdnd_hover: None,
        xdnd_pending: None,
        kb_focus: None,
        kb_prev_focus: None,
        kb_type: (String::new(), std::time::Instant::now()),
        keymap: None,
    };
    dock.icons.set_mac_remap(dock.theme.metrics.mac_style_icons);
    dock.rebuild_items();
    // R101: decode pinned icons in parallel before first
    // paint (serial in-draw rasterise measured 548 ms debug).
    {
        let names: Vec<&str> = dock.items.iter().map(|i| i.icon.as_str()).collect();
        let t0 = std::time::Instant::now();
        let n = dock.icons.prewarm(&names);
        println!("DOCK_PREWARM icons={n} ms={}", t0.elapsed().as_millis());
    }
    dock.draw(); // configure + shape while unmapped (0.1.1)
    let _ = dock.conn.map_window(dock.win);
    dock.scene.invalidate_present();
    let _ = dock.conn.flush();
    dock.draw();
    println!("DOCK_READY items={}", dock.items.len());
    // R5 dock IPC: "focus" enters keyboard mode (Ctrl+F3).
    let kb_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let wake_pipe = markhor_x11::WakePipe::new();
    {
        let flag = kb_flag.clone();
        let waker = wake_pipe.as_ref().map(|p| p.waker());
        markhor_ipc::serve_background("dock", move |req| {
            if req.get("cmd").and_then(|c| c.as_str()) == Some("focus") {
                flag.store(true, std::sync::atomic::Ordering::SeqCst);
                if let Some(w) = waker { w.wake(); }
                serde_json::json!({"ok": true})
            } else {
                serde_json::json!({"ok": false})
            }
        });
    }
    markhor_core::log("markhor-dock", &format!("DOCK_READY items={}", dock.items.len()));

    let mut cfg_mtime = std::fs::metadata(markhor_core::config_file("dock.toml"))
        .and_then(|m| m.modified())
        .ok();
    let mut last_size = markhor_x11::screen_size(&dock.conn, dock.screen);
    let mut last_cursor_name = theme_cursor_name(&dock);
    // Item I5: markhor-wm may publish _MARKHOR_COMP_OFF after our first
    // draw (startup race) — redraw when it flips so the
    // wallpaper backdrop appears. v0.0.18: seed with the
    // opposite of the current value so the first loop pass
    // always redraws once — if the compositor came up
    // between our first draw and this read, the flip was
    // otherwise never observed and the startup backdrop
    // (the D1 slab) stayed.
    let mut last_comp_off = !markhor_x11::comp_off(&dock.conn, dock.root);
    let mut hide_pending: Option<(bool, std::time::Instant)> = None;
    // v0.0.211: dock-band occupancy cache (the client scan
    // is several round-trips per window; 200 ms staleness is
    // invisible next to the hide delay and keeps the 25 ms
    // loop cheap while the band stays clear).
    let mut band_cache: Option<(std::time::Instant, bool)> = None;
    // v0.0.225: fullscreen-client scan cache (same 200 ms
    // reasoning as band_cache).
    let mut fs_cache: Option<(std::time::Instant, bool)> = None;
    let mut last_restack = std::time::Instant::now();
    // Perf 2026-12-23: restack scan cache — root child list
    // at the last full scan + when it ran. Unchanged stacking
    // re-scans at most every 2 s (an ABOVE flip with no
    // stacking change), changed stacking scans at once; the
    // per-window attribute/property queries were ~20 X round
    // trips every 400 ms at idle.
    let mut restack_children: Vec<Window> = Vec::new();
    let mut last_full_restack = std::time::Instant::now() - std::time::Duration::from_secs(10);
    // v0.1.4 frame loop (measured root cause, scripts/
    // dock-perf.sh): the old loop ran FULL housekeeping
    // (launchpad/lock round-trips, theme poll, stat,
    // query_pointer, layout) then ONE event, sleeping 25 ms
    // when the queue was momentarily empty. Comp-off shape
    // changes generate ~8 Exposes per motion event, so a
    // 120 Hz sweep backlogged until the Dock drew pointer
    // positions 0.7-0.9 s old (debug/weak CPU), answered
    // every Expose burst with a full-bar present (41-45
    // MB/s PutImage), and comp-on frame intervals quantised
    // to the 25 ms sleep (burst, gap, burst). Now:
    // housekeeping at most every 40 ms, events DRAINED with
    // motion coalesced to the latest, Expose = region damage
    // only, and frames paced at frame_fps while anything
    // animates (small surface: frame_fps even comp-off/RDP;
    // full-screen surfaces keep the reduced cap). Settled =
    // no frames at all.
    let mut last_housekeeping = std::time::Instant::now() - std::time::Duration::from_secs(1);
    let mut last_step = std::time::Instant::now();
    let mut next_frame = std::time::Instant::now();
    let mut animating = false;
    let mut last_icon_sig = (dock.theme.theme.icon_theme.clone(), dock.theme.theme.mode.clone(), dock.theme.metrics.mac_style_icons);
    let mut last_calendar_date = markhor_render::calendar_icon_date();
    'main: loop {
        if kb_flag.swap(false, std::sync::atomic::Ordering::SeqCst) {
            if let Some(p) = &wake_pipe { p.drain(); }
            dock.kb_enter();
        }
        // 2026-12-19 low-spec idle: housekeeping is several X
        // round-trips + config stats (launchpad, theme/cfg
        // mtimes, query_pointer, fullscreen/band/lock/restack
        // scans on their own cadences). At 40 ms forever that
        // measured 1.4% of a core doing nothing (debug, 2-CPU
        // proof) on the owner's 2-core QEMU. 40 ms only while
        // something can be waiting on it — pointer on the
        // Dock, a label/menu/animation/drag live, a hide flip
        // pending, or hidden (the bottom-edge reveal must
        // answer fast); settled and shown, 120 ms still lands
        // theme/config/fullscreen changes imperceptibly.
        let housekeeping_ms = if dock.pointer_x >= 0
            || dock.label_pending.is_some()
            || dock.menu.is_open()
            || dock.drag_resize.is_some()
            || dock.hidden
            || dock.dirty
            || animating
            || hide_pending.is_some()
        {
            40
        } else {
            120
        };
        if last_housekeeping.elapsed() >= std::time::Duration::from_millis(housekeeping_ms) {
        last_housekeeping = std::time::Instant::now();
        // Live Calendar icon at midnight: calendar_icon_date
        // is cached in markhor-render (re-read at most once a
        // minute and once just past local midnight), so this
        // poll is a lock + compare. The date is in the item's
        // node version, so one dirty frame repaints exactly
        // that icon — settled Dock included, no restart, no
        // pointer movement needed.
        {
            let today = markhor_render::calendar_icon_date();
            if today != last_calendar_date {
                last_calendar_date = today;
                dock.dirty = true;
                let msg = format!("DOCK_CALENDAR_DATE {:04}-{:02}-{:02}", today.0, today.1, today.2);
                println!("{msg}");
                markhor_core::log("markhor-dock", &msg);
            }
        }
        // v0.0.31: Markpad open/close (also on PropertyNotify
        // below; the poll makes it robust to a missed event).
        dock.sync_launchpad();
        dock.sync_lock();
        // v0.0.19 dock label delay: show only after
        // dock_label_delay_ms of continuous hover on the same
        // icon (label_pending is (re)armed on every hover change
        // in the motion handler; magnification is unaffected).
        if let Some((idx, since)) = dock.label_pending {
            let delay = dock.theme.metrics.dock_label_delay_ms;
            if dock.hover != idx {
                dock.label_pending = None;
            } else if since.elapsed().as_millis() as u64 >= delay {
                dock.label_pending = None;
                {
                    if let Some(item) = dock.items.get(idx as usize).filter(|i| !i.separator) {
                        let label = item.label.clone();
                        let cx = dock.item_center_root(idx as usize);
                        dock.show_label(&label, cx);
                        println!("DOCK_LABEL shown icon={} delay_ms={}", label, delay);
                        markhor_core::log(
                            "markhor-dock",
                            &format!("DOCK_LABEL shown icon={} delay_ms={}", label, delay),
                        );
                    }
                }
            }
        }
        // Live RANDR resize (v0.0.9 item A): draw() re-centres and
        // re-sizes the Dock window from the live screen size.
        {
            let cur = markhor_x11::screen_size(&dock.conn, dock.screen);
            if cur != last_size {
                last_size = cur;
                dock.draw();
                println!("DOCK_RESIZED {}x{}", cur.0, cur.1);
                markhor_core::log("markhor-dock", &format!("DOCK_RESIZED {}x{}", cur.0, cur.1));
            }
        }
        if dock.theme.poll() {
            // Item P4: cursor theme changes apply live here too.
            let cn = theme_cursor_name(&dock);
            if cn != last_cursor_name {
                last_cursor_name = cn.clone();
                dock.cursors = markhor_x11::CursorTheme::load(&cn);
                println!("DOCK_CURSOR_THEME_LIVE {}", cn);
            }
            dock.icons.set_theme(&dock.theme.theme.icon_theme.clone());
            dock.icons.set_mac_remap(dock.theme.metrics.mac_style_icons);
            // v0.1.4: a metrics slider drag (opacity, magnifi-
            // cation size, speed) must not rescan every
            // .desktop per tick — rebuild items only when the
            // icon identity changed; tokens apply via dirty.
            let sig = (dock.theme.theme.icon_theme.clone(), dock.theme.theme.mode.clone(), dock.theme.metrics.mac_style_icons);
            if sig != last_icon_sig {
                last_icon_sig = sig;
                dock.rebuild_items();
            }
            dock.dirty = true;
        }
        {
            let co = markhor_x11::comp_off(&dock.conn, dock.root);
            if co != last_comp_off {
                last_comp_off = co;
                // v0.0.249 (.67 smoke: black Dock corners
                // comp-off on a fresh install, clean in
                // local comp-off proofs): the startup race
                // can leave a comp-on halo/full shape cached
                // as "already applied" when the WM publishes
                // comp-off. A compositor flip now forgets
                // every shape cache, so the next draw
                // re-shapes from scratch either way.
                dock.shape_b_key = (0, 0, 0, 0, 0, false, 0, Vec::new());
                dock.shape_key = (0, 0, 0, 0, 0, Vec::new());
                markhor_render::forget_shaped_cache(dock.win);
                dock.scene.invalidate_present();
                dock.draw();
            }
        }
        // S4-023: Trash full/empty follows the real store
        // (1 s poll; trashing in Minder changes no client list).
        if dock.trash_rx.is_none() && dock.trash_check_at.elapsed() >= std::time::Duration::from_secs(1) {
            dock.trash_check_at = std::time::Instant::now();
            let (tx, rx) = std::sync::mpsc::channel();
            dock.trash_rx = Some(rx);
            std::thread::spawn(move || { let _ = tx.send(trash_counts().0); });
        }
        if let Some(rx) = &dock.trash_rx {
            if let Ok(n) = rx.try_recv() {
            dock.trash_rx = None;
            if (n > 0) != (dock.trash_n > 0) {
                dock.trash_n = n;
                println!("DOCK_TRASH_STATE items={}", n);
                dock.rebuild_items();
                dock.dirty = true;
            } else {
                dock.trash_n = n;
            }
            }
            if dock.xdnd_pending.as_ref().map(|p| std::time::Instant::now() > p.3).unwrap_or(false) {
                dock.xdnd_pending = None; // source never answered
            }
        }
        let now_mtime = std::fs::metadata(markhor_core::config_file("dock.toml"))
            .and_then(|m| m.modified())
            .ok();
        if now_mtime != cfg_mtime {
            cfg_mtime = now_mtime;
            let old_pos = dock.cfg.position.clone();
            dock.cfg = load_cfg(dock.theme.metrics.dock_icon_size);
            if dock.cfg.position != old_pos {
                println!("DOCK_POSITION {}", dock.cfg.position);
                markhor_core::log("markhor-dock",
                    &format!("DOCK_POSITION {}", dock.cfg.position));
                dock.shape_key = (0, 0, 0, 0, 0, Vec::new());
                dock.shape_b_key = (0, 0, 0, 0, 0, false, 0, Vec::new());
                dock.last_configure = (i32::MIN, 0, 0, 0, false);
                dock.centres_sig = 0;
                dock.scene.invalidate_present();
                dock.hide_label();
            }
            band_cache = None;
            dock.rebuild_items();
            // Settings turning auto-hide OFF must unhide a
            // hidden Dock (the loop below only runs while
            // autohide is on, so it could never reveal).
            if !dock.cfg.autohide && dock.hidden {
                dock.set_hidden(false, "autohide-off");
            } else {
                dock.draw();
            }
        }
        // Auto-hide / fullscreen-hide management from LIVE
        // pointer position (v0.0.225), with the
        // autohide_delay_ms token: the state flips only
        // after the pointer has stayed in the new zone for
        // the configured delay, so edge grazes don't
        // flicker the Dock. Reveal zone is
        // dock_reveal_zone_px tall at the screen bottom
        // AND inside the Dock's x-range (was: any x, so a
        // pointer parked at a bottom corner in RDP kept
        // the Dock revealed over a maximised window), and
        // pointer-on-Dock is computed from root coords
        // every pass (was: stale pointer_x from the last
        // MotionNotify — a missed LeaveNotify stranded it
        // shown). Fullscreen hides regardless of autohide
        // (macOS); reveal on bottom-edge hover only, hide
        // again when the pointer leaves.
        if !dock.launchpad_hidden && !dock.menu.is_open() && dock.kb_focus.is_none() {
            let root_id = dock.root;
            let pointer = dock.conn.query_pointer(root_id)
                .ok().and_then(|q| q.reply().ok())
                .map(|r| (r.root_x as i32, r.root_y as i32));
            if let Some((px, py)) = pointer {
                let (sw, sh) = markhor_x11::screen_size(&dock.conn, dock.screen);
                let (total_w, height, _) = dock.layout();
                let reveal = dock.theme.metrics.dock_reveal_zone_px;
                // Along-axis range + distance from own edge.
                let (along, along_screen, from_edge) = match dock.pos() {
                    "top" => (px, sw as i32, py),
                    "left" => (py, sh as i32, px),
                    "right" => (py, sh as i32, sw as i32 - 1 - px),
                    _ => (px, sw as i32, sh as i32 - 1 - py),
                };
                let dock_x = (along_screen - total_w) / 2;
                let in_x = along >= dock_x && along < dock_x + total_w;
                let in_reveal = in_x && from_edge < reveal.max(1);
                let on_dock = in_x && !dock.hidden
                    && from_edge < height + dock.theme.metrics.dock_bottom_margin + dock.headroom();
                // Keep magnification/hover state honest too:
                // if the live pointer is off the Dock, no
                // stale pointer_x may keep icons magnified.
                if !on_dock && dock.pointer_x >= 0 && !dock.hidden
                    && dock.drag_resize.is_none() && dock.press.is_none()
                {
                    dock.pointer_x = -1;
                    dock.pointer_root_x = -1;
                    dock.hover = -1;
                    dock.hide_label();
                    dock.dirty = true;
                }
                let fs_active = match fs_cache {
                    Some((at, v)) if at.elapsed() < std::time::Duration::from_millis(200) => v,
                    _ => {
                        let v = dock.fullscreen_active();
                        fs_cache = Some((std::time::Instant::now(), v));
                        v
                    }
                };
                // Band scan only when it can change the
                // decision (autohide, not fullscreen, pointer
                // away from reveal zone and off the Dock).
                let band_occupied = if !dock.cfg.autohide || fs_active || on_dock || in_reveal {
                    true // decision short-circuits before band
                } else {
                    match band_cache {
                        Some((at, v)) if at.elapsed() < std::time::Duration::from_millis(200) => v,
                        _ => {
                            let v = dock.dock_band_occupied();
                            band_cache = Some((std::time::Instant::now(), v));
                            v
                        }
                    }
                };
                match dock_visibility_decision(
                    dock.cfg.autohide, fs_active,
                    sh as i32 - 1 - from_edge, sh as i32, reveal,
                    in_reveal, on_dock, band_occupied,
                ) {
                    Some((should_hide, reason)) => {
                        if should_hide != dock.hidden {
                            // Fullscreen hide/reveal is
                            // immediate (macOS); the delay
                            // token governs autohide flips.
                            let delay = if fs_active { 0 } else { dock.cfg.autohide_delay_ms };
                            if delay <= 0 {
                                dock.set_hidden(should_hide, reason);
                                hide_pending = None;
                            } else {
                                match hide_pending {
                                    Some((target, since)) if target == should_hide => {
                                        if since.elapsed().as_millis() as i64 >= delay {
                                            dock.set_hidden(should_hide, reason);
                                            hide_pending = None;
                                        }
                                    }
                                    _ => hide_pending = Some((should_hide, std::time::Instant::now())),
                                }
                            }
                        } else {
                            hide_pending = None;
                        }
                    }
                    None => {
                        // Neither autohide nor fullscreen: a
                        // Dock hidden by either must come back.
                        hide_pending = None;
                        if dock.hidden {
                            dock.set_hidden(false, "autohide-off-fullscreen-exit");
                        }
                    }
                }
            }
        }
        // v0.0.180: keep the Dock stacked above client
        // windows even when a client raises itself —
        // draw() only re-raises on Dock-side triggers, so
        // a fullscreen app could bury it and clicks died.
        // v0.0.225: in fullscreen the Dock is HIDDEN
        // except while revealed by bottom-edge hover, so
        // this restack (skipped while hidden) only keeps
        // the revealed Dock responsive over fullscreen,
        // it no longer parks it there. Never while our
        // menu is open (would bury the menu) or Markpad
        // holds us unmapped. The label, when shown,
        // re-raises above the Dock.
        if last_restack.elapsed().as_millis() >= 400
            && !dock.hidden && !dock.launchpad_hidden && !dock.lock_hidden && !dock.menu.is_open()
        {
            last_restack = std::time::Instant::now();
            // Only restack when a non-ABOVE window (a
            // client frame) actually sits above us, and
            // slot in directly above the topmost such
            // window — shell overlays carrying
            // _NET_WM_STATE_ABOVE (Moonlight, Control
            // Center, menus) stay above the Dock.
            if let Ok(tree) = dock.conn.query_tree(dock.root) {
                if let Ok(reply) = tree.reply() {
                    let stacking_changed = reply.children != restack_children;
                    if stacking_changed {
                        restack_children = reply.children.clone();
                    }
                    if (stacking_changed
                        || last_full_restack.elapsed() >= std::time::Duration::from_secs(2))
                        && reply.children.iter().position(|w| *w == dock.win).is_some()
                    {
                        last_full_restack = std::time::Instant::now();
                        let pos = reply.children.iter().position(|w| *w == dock.win).unwrap();
                        let mut bury: Option<Window> = None;
                        for w in &reply.children[pos + 1..] {
                            if Some(*w) == dock.label_win {
                                continue;
                            }
                            let viewable = dock.conn.get_window_attributes(*w)
                                .ok().and_then(|c| c.reply().ok())
                                .map(|a| a.map_state == x11rb::protocol::xproto::MapState::VIEWABLE)
                                .unwrap_or(false);
                            if !viewable {
                                continue;
                            }
                            let above = dock.conn.get_property(
                                false, *w, dock.atoms.net_wm_state,
                                AtomEnum::ATOM, 0, 8)
                                .ok().and_then(|c| c.reply().ok())
                                .and_then(|p| p.value32().map(|mut v| {
                                    v.any(|x| x == dock.atoms.net_wm_state_above)
                                }))
                                .unwrap_or(false);
                            if !above {
                                bury = Some(*w);
                            }
                        }
                        if let Some(sib) = bury {
                            let _ = dock.conn.configure_window(
                                dock.win,
                                &ConfigureWindowAux::new()
                                    .sibling(sib)
                                    .stack_mode(StackMode::ABOVE),
                            );
                            if dock.label_shown {
                                if let Some(lw) = dock.label_win {
                                    let _ = dock.conn.configure_window(
                                        lw,
                                        &ConfigureWindowAux::new()
                                            .sibling(dock.win)
                                            .stack_mode(StackMode::ABOVE),
                                    );
                                }
                            }
                            let _ = dock.conn.flush();
                        }
                    }
                }
            }
        }
        } // housekeeping (<= every 40 ms)
        // Drain everything pending; keep only the LATEST
        // motion (older positions are history, drawing them
        // is the lag). An open menu sees every event.
        let mut events: Vec<Event> = Vec::new();
        loop {
            match dock.conn.poll_for_event() {
                Ok(Some(e)) => { if matches!(e, Event::MotionNotify(_)) { dock.perf_motion += 1; } events.push(e); }
                Ok(None) => break,
                Err(_) => break 'main,
            }
            if events.len() >= 512 { break; }
        }
        if !dock.menu.is_open() {
            if let Some(last) = events.iter().rposition(|e| matches!(e, Event::MotionNotify(_))) {
                let mut i = 0;
                events.retain(|e| { let keep = !matches!(e, Event::MotionNotify(_)) || i == last; i += 1; keep });
            }
        }
        'events: for event in events {
        // Item I1: an open context menu gets first claim on
        // every event.
        if dock.menu.is_open() {
            match dock.menu.handle_event(&dock.conn, &event) {
                markhor_appkit::menu::Outcome::Action(a) => {
                    dock.menu_action(&a);
                    let _ = dock.conn.flush();
                    continue 'events;
                }
                markhor_appkit::menu::Outcome::Closed => {
                    dock.draw();
                    let _ = dock.conn.flush();
                    continue 'events;
                }
                markhor_appkit::menu::Outcome::Consumed => {
                    let _ = dock.conn.flush();
                    continue 'events;
                }
                markhor_appkit::menu::Outcome::Ignored => {}
            }
        }
        if dock.handle_xdnd(&event) {
            let _ = dock.conn.flush();
            continue 'events;
        }
        match event {
            Event::Expose(e) => {
                dock.perf_expose += 1;
                // v0.1.4: region damage, never a full present
                // (the shape-change expose storm). Every rect
                // in the burst is recorded; the paced frame
                // below presents exactly those rects merged
                // with its own damage.
                if e.window == dock.win {
                    dock.scene.damage_region(e.x as i32, e.y as i32, e.width as i32, e.height as i32);
                    dock.dirty = true;
                }
            }
            Event::PropertyNotify(e) => {
                // 2026-12-19 scroll flicker: root properties
                // change constantly (active window, stacking,
                // our own icon centres) and every one used to
                // cost a launchpad round-trip; worse, the WM
                // republishes _NET_CLIENT_LIST on every focus
                // — wheel ticks included — and a same-value
                // rewrite still notifies, so scrolling an app
                // rescanned every .desktop and repainted the
                // Dock per tick (60 draws / 40 ticks measured).
                // Sync only what the atom names, and rebuild
                // only when the list really changed. The 40/
                // 160 ms housekeeping poll still covers a
                // missed launchpad/lock transition.
                if e.atom == dock.launchpad_atom {
                    dock.sync_launchpad();
                }
                if e.atom == dock.atoms.net_client_list {
                    let clients = markhor_x11::get_cardinals(
                        &dock.conn, dock.root, dock.atoms.net_client_list);
                    if client_list_changed(&dock.last_client_list, &clients) {
                        band_cache = None;
                        fs_cache = None;
                        dock.rebuild_items();
                        dock.draw();
                    }
                }
            }
            Event::EnterNotify(_) => {
                let size = dock.theme.theme.cursor_size;
                dock.cursors.apply(&dock.conn, dock.win, "pointer", size as u32, &dock.atoms);
            }
            Event::LeaveNotify(_) => {
                dock.pointer_x = -1;
                dock.pointer_root_x = -1;
                dock.label_pending = None;
                if dock.hover != -1 {
                    dock.hover = -1;
                    dock.hide_label();
                }
                dock.dirty = true; // icons ease back down
            }
            Event::MotionNotify(e) => {
                // Round-1: a press whose release was
                // delivered elsewhere (focus change,
                // synthetic input) stayed armed, so the
                // next plain pointer move became a
                // reorder drag. Motion with button 1 up
                // cancels the press/resize.
                if u16::from(e.state) & 256 == 0 {
                    if dock.press.take().is_some() {
                        dock.dirty = true;
                    }
                    dock.drag_resize = None;
                }
                dock.perf_motion_xtime = e.time;
                dock.pointer_root_x = if dock.vertical() { e.root_y as i32 } else { e.root_x as i32 };
                let mg = dock.margin();
                // Bar coords (u along, v from centre-facing
                // edge) for whichever edge the dock is on.
                let (_, thick, _) = dock.layout();
                let (x, y) = match dock.pos() {
                    "top" => (e.event_x as i32 - dock.bar_bx, thick - (e.event_y as i32 - mg)),
                    "left" => (e.event_y as i32 - dock.bar_bx, thick - (e.event_x as i32 - mg)),
                    "right" => (e.event_y as i32 - dock.bar_bx, e.event_x as i32 - mg - dock.headroom()),
                    _ => (e.event_x as i32 - dock.bar_bx, e.event_y as i32 - mg - dock.headroom()),
                };
                if let Some((id, start_root_x, dragging)) = dock.press.clone() {
                    // S4-016: past 6 px a press on a reorderable
                    // icon becomes a drag; icons swap live.
                    let root_along = if dock.vertical() { e.root_y as i32 } else { e.root_x as i32 };
                    if !dragging && (root_along - start_root_x).abs() > 6
                        && dock.drag_section(&id).is_some()
                    {
                        dock.press = Some((id.clone(), start_root_x, true));
                        dock.hide_label();
                        dock.label_pending = None;
                        println!("DOCK_DRAG_BEGIN id={}", id);
                    }
                    if dock.press.as_ref().map(|p| p.2).unwrap_or(false) {
                        dock.drag_to(&id, x);
                    }
                } else if let Some((start_y, start_size)) = dock.drag_resize {
                    // Root coords; delta = drag toward screen
                    // centre grows the dock, any edge.
                    let delta = match dock.pos() {
                        "top" => e.root_y as i32 - start_y,
                        "left" => e.root_x as i32 - start_y,
                        "right" => start_y - e.root_x as i32,
                        _ => start_y - e.root_y as i32,
                    };
                    let new_size = (start_size + delta).clamp(
                        dock.theme.metrics.dock_min_icon,
                        dock.theme.metrics.dock_max_icon,
                    );
                    if dock.cfg.icon_size != Some(new_size) {
                        dock.cfg.icon_size = Some(new_size);
                        save_cfg(&dock.cfg);
                        dock.dirty = true;
                    }
                } else {
                    // Top-edge strip -> resize cursor; elsewhere hand
                    // cursor. v0.0.28: apply only on zone change
                    // (was an X round-trip per motion event).
                    thread_local! {
                        // S14-139/140: guard on (name, size,
                        // theme generation), not name alone —
                        // a live theme/size change must re-apply
                        // even inside the same hover zone. (The
                        // WM also re-dresses this window via
                        // _MARKHOR_CURSOR; this keeps the Dock
                        // correct standalone too.)
                        static LAST_CURSOR: std::cell::Cell<(&'static str, i32, u64)> =
                            std::cell::Cell::new(("", 0, 0));
                    }
                    // Resize strip is the card's top edge only;
                    // y < 0 is a protruding magnified icon.
                    let want = if (0..=4).contains(&y) {
                        if dock.vertical() { "ew-resize" } else { "ns-resize" }
                    } else { "pointer" };
                    let want_key = (want, dock.theme.theme.cursor_size, dock.theme.generation);
                    if LAST_CURSOR.with(|c| c.get()) != want_key {
                        LAST_CURSOR.with(|c| c.set(want_key));
                        let size = dock.theme.theme.cursor_size;
                        dock.cursors.apply(&dock.conn, dock.win, want, size as u32, &dock.atoms);
                    }
                    dock.pointer_x = x;
                    let hit = dock
                        .hits
                        .iter()
                        .find(|(hx, hw, _)| x >= *hx && x < hx + hw)
                        .map(|(_, _, i)| *i as i32)
                        .unwrap_or(-1);
                    let hover_changed = hit != dock.hover;
                    if hover_changed {
                        dock.hover = hit;
                        dock.hide_label();
                        // Arm (or restart) the label delay for the
                        // newly hovered icon; the loop-top check
                        // shows it after dock_label_delay_ms of
                        // continuous hover on THIS icon.
                        dock.label_pending = if hit >= 0
                            && dock.items.get(hit as usize).map(|i| !i.separator).unwrap_or(false)
                        {
                            Some((hit, std::time::Instant::now()))
                        } else {
                            None
                        };
                    }
                    // v0.0.28: redraw only when something visual
                    // changes — magnification tracking, or a hover
                    // transition. Plain motion over the Dock used
                    // to repaint the whole bar per event.
                    // v0.0.211: magnification tracks in every
                    // profile, comp-off/RDP included.
                    if hover_changed || dock.cfg.magnification {
                        dock.dirty = true; // paced frame below
                    }
                }
            }
            Event::KeyPress(e) => {
                if dock.kb_focus.is_some() {
                    dock.kb_key(e.detail, u16::from(e.state));
                }
            }
            Event::ButtonPress(e) => {
                // Pointer use ends keyboard mode (focus is
                // already wherever the click lands).
                if dock.kb_focus.is_some() { dock.kb_exit(false); }
                dock.label_pending = None;
                let mg = dock.margin();
                let (_, thick, _) = dock.layout();
                let (x, y) = match dock.pos() {
                    "top" => (e.event_x as i32 - dock.bar_bx, thick - (e.event_y as i32 - mg)),
                    "left" => (e.event_y as i32 - dock.bar_bx, thick - (e.event_x as i32 - mg)),
                    "right" => (e.event_y as i32 - dock.bar_bx, e.event_x as i32 - mg - dock.headroom()),
                    _ => (e.event_x as i32 - dock.bar_bx, e.event_y as i32 - mg - dock.headroom()),
                };
                if e.detail == 3 {
                    // Right-click: context menu for the item, or
                    // the Dock's own menu on empty area (item P7).
                    dock.hide_label();
                    if let Some(&(_, _, idx)) = dock.hits.iter().find(|(hx, hw, _)| x >= *hx && x < hx + hw) {
                        let along = if dock.vertical() { e.root_y as i32 } else { e.root_x as i32 };
                        dock.open_item_menu(idx, along, e.root_y as i32);
                    } else {
                        let along = if dock.vertical() { e.root_y as i32 } else { e.root_x as i32 };
                        dock.open_dock_menu(along, e.root_y as i32);
                    }
                } else if e.detail != 1 {
                    // 2026-12-19: wheel (4-7) and back/forward
                    // (8/9) are ButtonPress too — every one of
                    // them used to fall through to activate, so
                    // scrolling over the Dock launched/raised
                    // the app under the pointer per tick (and
                    // would now toggle it). Only left acts.
                } else if (0..=4).contains(&y) {
                    // y < 0 is a protruding magnified icon:
                    // activate it, never start a resize.
                    let cross = if dock.vertical() { e.root_x as i32 } else { e.root_y as i32 };
                    dock.drag_resize = Some((cross, dock.base_icon()));
                } else if let Some(&(_, _, idx)) = dock.hits.iter().find(|(hx, hw, _)| x >= *hx && x < hx + hw) {
                    // S4-016: activation on RELEASE (macOS), so
                    // a moving press can reorder instead.
                    if let Some(item) = dock.items.get(idx).filter(|i| !i.separator) {
                        let along = if dock.vertical() { e.root_y as i32 } else { e.root_x as i32 };
                        dock.press = Some((item.id.clone(), along, false));
                        dock.dirty = true; // press dip this frame
                    }
                }
            }
            Event::ButtonRelease(e) => {
                dock.drag_resize = None;
                if e.detail == 1 {
                    if let Some((id, _, dragging)) = dock.press.take() {
                        if dragging {
                            dock.persist_order();
                            dock.draw();
                        } else if let Some(idx) = dock.items.iter().position(|i| i.id == id) {
                            dock.activate_or_launch(idx, true);
                        }
                    }
                }
            }
            _ => {}
        }
        } // events
        let _ = dock.conn.flush();
        // Paced frame: step the animation by real dt and draw
        // once per frame_fps interval while dirty/moving.
        let now = std::time::Instant::now();
        if (dock.dirty || animating) && now >= next_frame {
            let fps = dock.theme.metrics.frame_fps.clamp(24, 120) as f64;
            let dt_ms = (now.duration_since(last_step).as_secs_f64() * 1000.0).clamp(0.0, 100.0);
            last_step = now;
            animating = dock.step_animation(dt_ms);
            dock.animating_frame = animating;
            dock.dirty = false;
            dock.draw();
            dock.animating_frame = false;
            let _ = dock.conn.flush();
            // Advance from the SCHEDULE, not from now, so
            // sleep quantisation cannot drift 60 fps to 52.
            let interval = std::time::Duration::from_secs_f64(1.0 / fps);
            next_frame = if next_frame + interval > now { next_frame + interval } else { now + interval };
        } else if dock.dirty || animating {
            // Frame owed but not due: nap briefly so fresh
            // motion still lands in the same frame. Blocking
            // on the socket (perf 2026-12-23) wakes the
            // instant that motion arrives.
            markhor_x11::wait_readable(&dock.conn, 1);
        } else {
            last_step = now;
            // Settled: housekeeping cadence is 120 ms, so a
            // 25 ms socket wait (was 8 ms sleep, 183 ctxt/s
            // measured) loses nothing — pointer/property
            // events wake it immediately.
            let extra: Vec<i32> = wake_pipe.as_ref().map(|p| vec![p.read_fd()]).unwrap_or_default();
            markhor_x11::wait_readable_fds(&dock.conn, &extra, 25);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Owner defect T4: separator gaps symmetric, Trash centred
    /// in its slot, equal card insets at both ends — for the
    /// default metrics and a spread of icon sizes/paddings,
    /// with and without pinned files right of the separator.
    #[test]
    fn kb_step_wraps_and_skips_separators() {
        let seps = [false, false, true, false];
        assert_eq!(kb_step(&seps, None, 1), Some(0));
        assert_eq!(kb_step(&seps, None, -1), Some(3));
        assert_eq!(kb_step(&seps, Some(1), 1), Some(3));
        assert_eq!(kb_step(&seps, Some(3), 1), Some(0));
        assert_eq!(kb_step(&seps, Some(0), -1), Some(3));
        assert_eq!(kb_step(&[true, true], None, 1), None);
        assert_eq!(kb_step(&[], None, 1), None);
    }

    #[test]
    fn dock_position_map_rect_edges() {
        // bar 400x70, mg 0 head 10 along_off 5
        assert_eq!(map_rect("bottom", 0, 10, 5, 70, 20, 8, 54, 54), (25, 18, 54, 54));
        assert_eq!(map_rect("top", 0, 10, 5, 70, 20, 8, 54, 54), (25, 8, 54, 54));
        assert_eq!(map_rect("left", 0, 10, 5, 70, 20, 8, 54, 54), (8, 25, 54, 54));
        assert_eq!(map_rect("right", 0, 10, 5, 70, 20, 8, 54, 54), (18, 25, 54, 54));
        // dot at v=65 (edge side) lands nearest screen edge
        assert_eq!(map_rect("left", 0, 10, 5, 70, 20, 65, 0, 0).0, 5);
        assert_eq!(map_rect("right", 0, 10, 5, 70, 20, 65, 0, 0).0, 75);
    }

    #[test]
    fn stack_entries_newest_first_capped() {
        let dir = std::env::temp_dir().join(format!("markhor-stack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["a.txt", "b.txt", "c.txt"] {
            std::fs::write(dir.join(name), b"x").unwrap();
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        std::fs::write(dir.join(".hidden"), b"x").unwrap();
        let entries = stack_entries(&dir, 2);
        assert_eq!(entries.len(), 2);
        assert!(entries[0].ends_with("c.txt"), "{entries:?}");
        assert!(entries[1].ends_with("b.txt"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn audit_20261220_fit_reorder_drop() {
        // S4-025: 20 pins + Trash + separator at 64 on 1280
        // overflowed to 1549 px; fitted bar must fit 1264.
        let fit = fitted_icon_size(64, 21, 1, 8, 4, 1280 - 16, 0.0);
        assert!(fit < 64, "fit={fit}");
        let widths: Vec<i32> = std::iter::repeat_n(fit, 21).chain([SEP_SLOT_W]).collect();
        assert!(dock_geometry(8, 4, &widths).0 <= 1280 - 16);
        // A bar that already fits keeps the configured size.
        assert_eq!(fitted_icon_size(48, 6, 1, 8, 4, 1264, 0.15), 48);
        // R12: configured below the 16px floor (dock_min_icon
        // token allows 8) must not panic in clamp(16, 8).
        assert_eq!(fitted_icon_size(8, 60, 1, 8, 4, 800, 0.0), 8);
        assert_eq!(fitted_icon_size(12, 60, 1, 8, 4, 800, 0.0), 12);
        // Small screen, many apps (S4-026).
        let small = fitted_icon_size(64, 21, 1, 8, 4, 1024 - 16, 0.0);
        let w2: Vec<i32> = std::iter::repeat_n(small, 21).chain([SEP_SLOT_W]).collect();
        assert!(dock_geometry(8, 4, &w2).0 <= 1024 - 16);
        // S4-016 reorder + missing-pin preservation.
        let mut v = vec!["a", "b", "c", "d"];
        assert_eq!(reorder_move(&mut v, 0, 2), 2);
        assert_eq!(v, vec!["b", "c", "a", "d"]);
        assert_eq!(merge_order(
            &["files".into(), "firefox".into(), "settings".into()],
            &["settings".into(), "files".into()]),
            vec!["settings".to_string(), "firefox".into(), "files".into()]);
        // S4-017/018 drop classification.
        let dir = std::env::temp_dir().join(format!("markhor-dock-drop-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(dir.join("markhor-clock.desktop"), b"x").unwrap();
        std::fs::write(dir.join("report.txt"), b"x").unwrap();
        assert_eq!(classify_drop(&dir.join("markhor-clock.desktop"), &["markhor-clock".into()]),
            Some(DropPin::App("markhor-clock".into())));
        assert!(matches!(classify_drop(&dir.join("report.txt"), &[]), Some(DropPin::File(_))));
        assert_eq!(classify_drop(&dir.join("gone.txt"), &[]), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn v014_magnification_bounce_blend() {
        // Target: +50% at the pointer, base far away, smooth
        // in between (float, no integer step).
        assert_eq!(magnification_target(48, 0.5, 100.0, 100.0), 72.0);
        assert_eq!(magnification_target(48, 0.5, 400.0, 100.0), 48.0);
        // §3.5 cap: magnification tops out at 1.6x (was 2.5x).
        assert!((magnification_target(48, 1.0, 100.0, 100.0) - 76.8).abs() < 0.01);
        let mid = magnification_target(48, 0.5, 150.0, 100.0);
        assert!(mid > 48.0 && mid < 72.0 && mid.fract() != 0.0, "{mid}");
        // Approach settles exactly (zero idle frames) and
        // snaps when motion is instant.
        let mut v = 48.0;
        let mut settled = false;
        for _ in 0..60 {
            let (nv, st) = approach(v, 72.0, markhor_theme::smoothing_alpha(16.7, 120), 0.3);
            v = nv; settled = st;
            if settled { break; }
        }
        assert!(settled && v == 72.0);
        assert_eq!(approach(48.0, 72.0, 1.0, 0.3), (72.0, true));
        // R144: a multi-second frame gap (suspend) settles
        // the spring instead of diverging.
        let (v, vel, settled) = spring_step(48.0, 0.0, 72.0, 9000.0);
        assert!(v.is_finite() && vel.is_finite());
        assert!(settled && (v - 72.0).abs() <= 0.3);
        // Bounce: rests at period edges, peaks mid-period,
        // intensity scales it, 0 intensity/period = none.
        assert_eq!(bounce_lift(0.0, 600, 48, 1.0), 0.0);
        assert!((bounce_lift(300.0, 600, 48, 1.0) - 24.0).abs() < 0.01);
        assert!(bounce_lift(300.0, 600, 48, 0.5) < bounce_lift(300.0, 600, 48, 1.0));
        assert!(bounce_lift(900.0, 600, 48, 1.0) < bounce_lift(300.0, 600, 48, 1.0));
        assert_eq!(bounce_lift(300.0, 0, 48, 1.0), 0.0);
        // Comp-off opacity blend ends.
        let fg = Rgba(1.0, 1.0, 1.0, 1.0);
        assert_eq!(blend_over(fg, (0.0, 0.0, 0.0), 1.0), fg);
        assert_eq!(blend_over(fg, (0.0, 0.0, 0.0), 0.5), Rgba(0.5, 0.5, 0.5, 1.0));
    }

    #[test]
    fn dock_geometry_symmetric() {
        for &(base, padding, gap) in &[(48, 8, 4), (64, 8, 4), (36, 6, 3), (72, 10, 6), (48, 8, 0)] {
            for right in [1usize, 3] {
                // 5 apps, separator, `right` items (files + Trash).
                let mut widths = vec![base; 5];
                widths.push(SEP_SLOT_W);
                widths.extend(vec![base; right]);
                let (total, slots) = dock_geometry(padding, gap, &widths);
                // Card insets: first slot and last slot (Trash).
                let left_inset = slots[0].0 - CARD_INSET;
                let (lx, lw) = *slots.last().unwrap();
                let right_inset = (total - CARD_INSET) - (lx + lw);
                assert_eq!(left_inset, padding, "base={base} right={right}");
                assert_eq!(right_inset, padding, "base={base} right={right}");
                // Separator line centred in its slot; gaps to the
                // neighbouring icons equal within 1 px (exact here).
                let (sx, sw_) = slots[5];
                let line_x = sx + (SEP_SLOT_W - 1) / 2;
                assert_eq!(line_x * 2 + 1, sx * 2 + sw_, "line on slot centre");
                let (px, pw) = slots[4];
                let (nx, _) = slots[6];
                let gap_left = line_x - (px + pw);
                let gap_right = nx - (line_x + 1);
                assert!((gap_left - gap_right).abs() <= 1, "{gap_left} vs {gap_right}");
                assert_eq!(gap_left, gap + (SEP_SLOT_W - 1) / 2);
                // Trash centre == its slot centre (exact: slot
                // width is the icon size it is drawn at).
                assert_eq!(lx + lw / 2, lx + base / 2);
            }
        }
    }


    #[test]
    fn dock_icon_group_centred_in_card() {
        // v0.0.180 owner screenshot: icons sat high
        // (top 10 / bottom 16 comp-off at defaults).
        // Icon+dot group must centre: top gap ==
        // bottom gap within 1 px, comp-off and
        // comp-on, across icon sizes/paddings.
        for &(base, padding, dot) in &[(48, 4, 10), (48, 8, 10), (64, 8, 10), (36, 6, 10), (72, 10, 12)] {
            let height = dock_height(base, padding, dot);
            for mg in [0, 34] {
                let (cy, ch) = dock_card_y_h(height, mg);
                let top = dock_icon_top(height, mg, base, base, dot);
                let group_bottom = top + base + (dot - 2);
                let top_gap = top - cy;
                let bottom_gap = (cy + ch) - group_bottom;
                // v0.0.224 downward bias (dot/5), the same
                // comp-on and comp-off since r300fix3, so
                // top_gap exceeds bottom_gap by 2*bias and
                // neither gap depends on mg.
                let bias = (dot / 5).min(4);
                assert_eq!(dock_card_y_h(height, mg), (0, height));
                assert!((top_gap - bottom_gap - 2 * bias).abs() <= 1,
                    "base={base} mg={mg} top_gap={top_gap} bottom_gap={bottom_gap} bias={bias}");
                // Magnified grows up from resting bottom,
                // always (v0.0.211 headroom; no card-top
                // clamp pushing overflow out of the bottom).
                let mag = dock_icon_top(height, mg, base, base + 16, dot);
                assert_eq!(mag + base + 16, top + base);
                // Dot centre inside card, below icon.
                let dy = dock_dot_y(height, mg, base, dot);
                assert!(dy > (top + base) as f64 && dy < (cy + ch) as f64);
            }
        }
        // Exact theme defaults (icon 48, padding 4,
        // dot 10): card 0..68, icon top gap 8, bottom
        // group gap 4, dot centre 61 — IDENTICAL comp-on
        // and comp-off (was top gap 2 comp-on / 7
        // comp-off on a 66/58 px card: the uneven ends).
        assert_eq!(dock_height(48, 4, 10), 68);
        for mg in [0, 34] {
            assert_eq!(dock_icon_top(68, mg, 48, 48, 10), 8);
            assert_eq!(dock_dot_y(68, mg, 48, 10), 61.0);
        }
    }

    #[test]
    fn magnification_headroom_and_icon_top() {
        // Owner case: icon 54, magnification 0.5, spacing_sm
        // 8. Headroom = ceil(54*0.5)+8+4 = 39; card height
        // dock_height(54, 8, 10) = 82, resting top 12,
        // magnified size 81, top 12+54-81 = -15 (above the
        // card, inside the headroom), bottom pinned at the
        // resting bottom — never clipped at the
        // card/screen bottom.
        assert_eq!(dock_headroom(54, true, 0.5, 8), 39); // R52 +4 shadow room
        assert_eq!(dock_headroom(54, false, 0.5, 8), 0);
        assert_eq!(dock_headroom(48, true, 0.5, 8), 36);
        assert_eq!(dock_headroom(55, true, 0.5, 8), 40); // ceil
        let (height, base, dot) = (dock_height(54, 8, 10), 54, 10);
        assert_eq!(height, 82);
        assert_eq!(dock_icon_top(height, 0, base, base, dot), 12);
        let mag_top = dock_icon_top(height, 0, base, 81, dot);
        assert_eq!(mag_top, -15);
        assert_eq!(mag_top + 81, 12 + base);
        assert!(mag_top + dock_headroom(base, true, 0.5, 8) >= 8);
        // Every size/magnification: magnified top fits in
        // headroom above the card (comp-off and comp-on).
        for &(b, pad) in &[(24, 8), (48, 8), (54, 8), (96, 8)] {
            let h = dock_height(b, pad, dot);
            let head = dock_headroom(b, true, 0.5, 8);
            let sz = b + (b as f64 * 0.5).ceil() as i32;
            for mg in [0, 68] {
                let (cy, _) = dock_card_y_h(h, mg);
                let top = dock_icon_top(h, mg, b, sz, dot);
                assert!(top >= cy - head, "b={b} mg={mg} top={top} head={head} cy={cy}");
            }
        }
    }

    #[test]
    fn protruding_icon_rects_only_magnified() {
        // Slots at magnified sizes; only icons grown past
        // the resting top gap protrude, separators never do.
        let slots = vec![(12, 54), (74, 81), (163, SEP_SLOT_W), (184, 60)];
        let seps = vec![false, false, true, false];
        let rects = protruding_icon_rects(&slots, &seps, 80, 0, 54, 10);
        // 81px icon: top -16 protrudes (rect expanded
        // 3 px so art/shadow never clips). 60px: top 5,
        // inside the card. Resting 54: top 11, inside.
        assert_eq!(rects, vec![(71, -19, 87, 87)]);
        // No magnification => no rects (card-only shape).
        let flat = vec![(12, 54), (74, 54)];
        assert!(protruding_icon_rects(&flat, &[false, false], 80, 0, 54, 10).is_empty());
    }

    #[test]
    fn bounce_minimum_and_end_padding() {
        // Fast app (running at 150 ms) still bounces two
        // full 600 ms periods; slow app ends on running
        // after that; failed launch caps at 6 periods.
        assert!(!bounce_should_end(150, 600, true));
        assert!(!bounce_should_end(1199, 600, true));
        assert!(bounce_should_end(1200, 600, true));
        assert!(!bounce_should_end(3000, 600, false));
        assert!(bounce_should_end(3601, 600, false));
        // r300fix3: ONE end inset in every state — the
        // card fills the bar, so the slot inset inside it
        // is CARD_INSET + dock_end_padding = 10 px at
        // defaults, magnification on or off (was 4/11
        // comp-on and 8/15 comp-off). Equal at both ends,
        // resting and magnified alike.
        assert_eq!(dock_end_padding(4, false), 6);
        assert_eq!(dock_end_padding(4, true), 6);
        for widths in [&[48, 48][..], &[77, 48][..]] {
            let (total, slots) = dock_geometry(dock_end_padding(4, true), 4, widths);
            assert_eq!(slots[0].0, 10);
            assert_eq!(total - (slots[1].0 + slots[1].1), 10);
        }
        // Radius token clamped to half the card thickness
        // so paint and shape agree on the rounded ends.
        assert_eq!(dock_card_radius(18.0, 68), 18.0);
        assert_eq!(dock_card_radius(36.0, 68), 34.0);
        assert_eq!(dock_card_radius(0.0, 68), 0.0);
        // Shape corners never cut square icon art.
        assert!(icon_shape_radius(81) <= 8);
    }

    #[test]
    fn autohide_reveal_zone_and_band() {
        let sh = 1080;
        // Reveal zone 16: bottom 16 rows reveal even with a
        // maximised window in the band; 17th row does not.
        assert_eq!(autohide_decision(sh - 1, sh, 16, false, true), (false, "pointer-in-reveal-zone"));
        assert_eq!(autohide_decision(sh - 16, sh, 16, false, true), (false, "pointer-in-reveal-zone"));
        assert_eq!(autohide_decision(sh - 17, sh, 16, false, true), (true, "pointer-away-band-occupied"));
        // Pointer on the Dock reveals from anywhere.
        assert_eq!(autohide_decision(400, sh, 16, true, true), (false, "pointer-on-dock"));
        // Band clear (only floating windows): never hide.
        assert_eq!(autohide_decision(400, sh, 16, false, false), (false, "band-clear"));
        assert_eq!(autohide_decision(0, sh, 16, false, false), (false, "band-clear"));
    }

    #[test]
    fn visibility_fullscreen_and_autohide() {
        let sh = 1080;
        // Fullscreen hides regardless of autohide/band.
        assert_eq!(
            dock_visibility_decision(false, true, 400, sh, 16, false, false, false),
            Some((true, "fullscreen-hidden")));
        assert_eq!(
            dock_visibility_decision(true, true, 400, sh, 16, false, false, true),
            Some((true, "fullscreen-hidden")));
        // Reveal only on Dock / in (x-scoped) reveal zone.
        assert_eq!(
            dock_visibility_decision(false, true, sh - 2, sh, 16, true, false, true),
            Some((false, "fullscreen-reveal-zone")));
        assert_eq!(
            dock_visibility_decision(false, true, sh - 40, sh, 16, false, true, true),
            Some((false, "fullscreen-pointer-on-dock")));
        // Pointer at bottom edge but OUTSIDE Dock x-range:
        // caller passes in_reveal=false; stays hidden even
        // though py is in the bottom rows.
        assert_eq!(
            dock_visibility_decision(false, true, sh - 1, sh, 16, false, false, true),
            Some((true, "fullscreen-hidden")));
        assert_eq!(
            dock_visibility_decision(true, false, sh - 1, sh, 16, false, false, true),
            Some((true, "pointer-away-band-occupied")));
        // Autohide paths unchanged.
        assert_eq!(
            dock_visibility_decision(true, false, sh - 2, sh, 16, true, false, true),
            Some((false, "pointer-in-reveal-zone")));
        assert_eq!(
            dock_visibility_decision(true, false, 400, sh, 16, false, false, false),
            Some((false, "band-clear")));
        // Neither: no management (caller unhides).
        assert_eq!(
            dock_visibility_decision(false, false, 400, sh, 16, false, false, true),
            None);
    }

    #[test]
    fn band_occupied_intersection_and_exclusions() {
        // Dock band: x 600..1320, y 994..1080 (height 80 +
        // margin 6 at 1920x1080-ish geometry).
        let band = (600, 994, 720, 86);
        let client = |x, y, w, h| (x, y, w, h, true, false);
        // Floating window above the band: clear.
        assert!(!band_occupied(band, &[client(700, 200, 800, 600)]));
        // Maximised window reaching the bottom: occupied.
        assert!(band_occupied(band, &[client(0, 28, 1920, 1052)]));
        // Window overlapping the band's x-range partially.
        assert!(band_occupied(band, &[client(1200, 900, 400, 200)]));
        // Window in the bottom strip but beside the Dock.
        assert!(!band_occupied(band, &[client(1400, 900, 400, 180)]));
        // Edge-touching is not intersecting.
        assert!(!band_occupied(band, &[client(700, 794, 400, 200)]));
        // Unviewable / excluded (desktop, shell ABOVE, the
        // Dock itself) never occupy the band.
        assert!(!band_occupied(band, &[(0, 0, 1920, 1080, false, false)]));
        assert!(!band_occupied(band, &[(0, 0, 1920, 1080, true, true)]));
        assert!(!band_occupied(band, &[]));
    }

    #[test]
    fn background_windows_never_make_dock_tiles() {
        // 2026-12-28 real HW: ibus/indicators in the Dock.
        let hidden = |inst: &str, class: &str, role: &str, types: &[&str]| {
            dock_window_hidden(inst, class, role, types, false, false, false, false)
        };
        assert!(hidden("ibus-ui-gtk3", "Ibus-ui-gtk3", "", &["NORMAL"]));
        assert!(hidden("indicator-sound", "Indicator-sound", "", &["NORMAL"]));
        assert!(hidden("ayatana-indicator-datetime", "Ayatana-indicator-datetime", "", &[]));
        assert!(hidden("nm-applet", "Nm-applet", "", &[]));
        assert!(hidden("xfce4-panel", "Xfce4-panel", "", &["DOCK"]));
        assert!(hidden("anything", "Anything", "", &["DESKTOP"]));
        assert!(hidden("anything", "Anything", "", &["NOTIFICATION"]));
        assert!(hidden("anything", "Anything", "", &["SPLASH"]));
        assert!(hidden("anything", "Anything", "tray", &["NORMAL"]));
        assert!(hidden("markhor-panel", "Markhor-panel", "", &["NORMAL"]));
        // Skip-taskbar, transient utility/dialog, dialog with a
        // normal sibling, NoDisplay-only identity.
        assert!(dock_window_hidden("a", "A", "", &["NORMAL"], true, false, false, false));
        assert!(dock_window_hidden("a", "A", "", &["UTILITY"], false, true, false, false));
        assert!(dock_window_hidden("a", "A", "", &["DIALOG"], false, true, false, false));
        assert!(dock_window_hidden("a", "A", "", &["DIALOG"], false, false, true, false));
        assert!(dock_window_hidden("a", "A", "", &["NORMAL"], false, false, false, true));
        // Real apps survive, including lookalike names and a
        // dialog-only foreign app.
        assert!(!hidden("firefox", "Firefox", "", &["NORMAL"]));
        assert!(!hidden("telegram-desktop", "TelegramDesktop", "", &["NORMAL"]));
        assert!(!hidden("github-desktop", "GitHubDesktop", "", &["NORMAL"]));
        assert!(!hidden("dockside", "Dockside", "", &["NORMAL"]));
        assert!(!hidden("panela", "Panela", "", &["NORMAL"]));
        assert!(!hidden("portal", "Portal", "", &["NORMAL"]));
        assert!(!dock_window_hidden("a", "A", "", &["DIALOG"], false, false, false, false));
        assert!(!dock_window_hidden("gimp", "Gimp", "", &["UTILITY"], false, false, false, false));
    }

    #[test]
    fn pwa_and_browser_are_separate_running_groups() {
        // r100fix1 (owner: Chrome + Claude PWA under one
        // icon): PWA and browser are separate Dock entries.
        assert_ne!(
            running_group_key("crx_abcdefghijklmnop", "chrome-abcdefghijklmnop-Default"),
            running_group_key("google-chrome", "Google-chrome"));
        assert_ne!(
            running_group_key("FFPWA-01ABC", "FFPWA-01ABC"),
            running_group_key("firefox", "Firefox"));
        // Two windows of the same PWA still share one tile.
        assert_eq!(
            running_group_key("crx_abcdefghijklmnop", "chrome-abcdefghijklmnop-Default"),
            running_group_key("crx_abcdefghijklmnop", "chrome-abcdefghijklmnop-Default"));
        assert_ne!(
            running_group_key("firefox", "Firefox"),
            running_group_key("google-chrome", "Google-chrome"));
        assert_eq!(browser_family("org.mozilla.firefox"), Some("firefox"));
        assert!(is_pwa_identity("chrome-examplecom-Default"));
        assert!(!is_pwa_identity("Google-chrome"));
        // R103: other Chromium vendors' PWA classes.
        assert!(is_pwa_identity("brave-abcdefghijklmnop-Default"));
        assert!(is_pwa_identity("msedge-abcdefghijklmnop-Default"));
        assert!(!is_pwa_identity("brave-browser"));
        assert_ne!(
            running_group_key("crx_abcdefghijklmnop", "brave-abcdefghijklmnop-Default"),
            running_group_key("brave-browser", "Brave-browser"));
        assert_eq!(running_group_key("xfce4-terminal", "Xfce4-terminal"),
                   running_group_key("Xfce4-terminal", ""));
        assert_ne!(running_group_key("a", "Alpha"), running_group_key("b", "Beta"));
    }

    #[test]
    fn identity_normalisation_matches_window_to_pin() {
        assert_eq!(norm_identity("org.mozilla.firefox"), "firefox");
        assert_eq!(norm_identity("Xfce4-terminal"), "xfce4terminal");
        let files = pin_spec("files").unwrap();
        assert!(item_matches_window(&files, "markhor-files", "Markhor-files"));
        assert!(!item_matches_window(&files, "markhor-music", "Markhor-music"));
    }

    #[test]
    fn unpinned_window_never_takes_other_kind_entry() {
        // R176: PWA entry exec basename is the browser binary.
        let pwa = markhor_core::apps::AppEntry::simple(
            "chrome-abcdefghijklmnop-Default", "Claude",
            vec!["google-chrome".into(), "--app-id=abcdefghijklmnop".into()],
            "chrome-abcdefghijklmnop-Default", "");
        let chrome = markhor_core::apps::AppEntry::simple(
            "google-chrome", "Google Chrome",
            vec!["google-chrome".into()], "google-chrome", "");
        // Normal Chrome window must not take the PWA entry.
        assert!(!app_matches_identity(&pwa, "google-chrome", "Google-chrome"));
        assert!(app_matches_identity(&chrome, "google-chrome", "Google-chrome"));
        // PWA window must not take the browser entry.
        assert!(!app_matches_identity(&chrome,
            "crx_abcdefghijklmnop", "chrome-abcdefghijklmnop-Default"));
        assert!(app_matches_identity(&pwa,
            "crx_abcdefghijklmnop", "chrome-abcdefghijklmnop-Default"));
    }

    #[test]
    fn pinned_identity_matches_desktop_id_recents() {
        // v0.0.53 duplicate-face defect: pinned "files" must
        // identity-match recent/running "markhor-files" (exec
        // basename), likewise terminal/settings; unrelated apps
        // must not match.
        for (pin, desktop) in [("files", "markhor-files"), ("settings", "markhor-settings")] {
            let it = pin_spec(pin).expect("pin");
            assert!(item_matches(&it, desktop), "{pin} vs {desktop}");
        }
        let files = pin_spec("files").unwrap();
        assert!(!item_matches(&files, "markhor-music"));
        assert!(item_matches(&files, "Markhor-files")); // WM_CLASS form
    }

    #[test]
    fn qemu_20261219_click_toggle_menu_anchor_client_list() {
        // Toggle: focused here minimises, minimised restores
        // (even if EWMH still calls it active), inactive and
        // other-desktop clicks activate.
        assert_eq!(dock_click_action(true, false, true), DockClick::Minimise);
        assert_eq!(dock_click_action(true, true, true), DockClick::Restore);
        assert_eq!(dock_click_action(false, true, false), DockClick::Restore);
        assert_eq!(dock_click_action(false, false, true), DockClick::Activate);
        assert_eq!(dock_click_action(true, false, false), DockClick::Activate);
        // Menu anchor, the measured baseline geometry: 1280x720,
        // Dock card top 640, 220x62 menu, gap 8, edge 4. The old
        // fixed click_y-190 put the Calendar menu at (533,485) —
        // 93 px above the Dock, centre 98 px off the icon.
        let (x, y) = dock_menu_origin(545, 640, 220, 62, 8, 1280, 720, 4);
        assert_eq!((x, y), (435, 570));
        assert_eq!(640 - (y + 62), 8, "bottom exactly gap above the Dock");
        assert_eq!(x + 110, 545, "centred on the icon");
        // Short Trash menu (36 px) anchors just as tightly.
        let (x, y) = dock_menu_origin(902, 640, 220, 36, 8, 1280, 720, 4);
        assert_eq!(640 - (y + 36), 8);
        assert_eq!(x + 110, 902);
        // Icons at the screen edges clamp on screen, never off.
        assert_eq!(dock_menu_origin(30, 640, 220, 62, 8, 1280, 720, 4).0, 4);
        assert_eq!(dock_menu_origin(1250, 640, 220, 62, 8, 1280, 720, 4).0, 1280 - 220 - 4);
        // A menu taller than the space above clamps to the top
        // edge instead of going negative.
        assert_eq!(dock_menu_origin(640, 640, 220, 700, 8, 1280, 720, 4).1, 4);
        // Client list: same set in any order is not a change
        // (the WM's focus republish), real arrivals are.
        assert!(!client_list_changed(&[1, 2, 3], &[3, 1, 2]));
        assert!(!client_list_changed(&[], &[]));
        assert!(client_list_changed(&[1, 2], &[1, 2, 3]));
        assert!(client_list_changed(&[1, 2], &[1, 3]));
        assert!(client_list_changed(&[1, 2], &[1]));
    }

    #[test]
    fn magnification_spring_settles_within_1px() {
        // §3.5 cap: never beyond 1.6x base, even if a token
        // asks for more.
        assert!((magnification_target(48, 1.5, 100.0, 100.0) - 76.8).abs() < 0.01);
        assert_eq!(magnification_target(48, 0.5, 1000.0, 100.0), 48.0);
        // §3.7 spring 170/22 at 60 fps: reaches within 1 px
        // of target quickly, settles exactly, no overshoot
        // blow-up on a long frame.
        let (mut x, mut v) = (48.0f64, 0.0f64);
        let mut settled_at = None;
        for frame in 0..120 {
            let (nx, nv, settled) = spring_step(x, v, 72.0, 16.7);
            x = nx; v = nv;
            assert!(x < 80.0, "bounded overshoot, got {x}");
            if settled { settled_at = Some(frame); break; }
        }
        assert!(settled_at.is_some(), "spring settles");
        assert_eq!(x, 72.0);
        assert!(settled_at.unwrap() < 60, "settles inside a second");
        // A 250 ms hitch frame stays stable.
        let (x2, _, _) = spring_step(48.0, 0.0, 72.0, 250.0);
        assert!(x2.is_finite() && (40.0..90.0).contains(&x2));
        // Neighbour falloff is monotonic in distance.
        let near = magnification_target(48, 0.5, 124.0, 100.0);
        let far = magnification_target(48, 0.5, 172.0, 100.0);
        assert!(near > far && far > 48.0);
    }

    #[test]
    fn force_quit_guards() {
        assert_eq!(parse_proc_stat_pgid("123 (my app) S 1 456 456 0"), Some(456));
        assert_eq!(parse_proc_stat_pgid("123 (weird)name) R 7 89 89"), Some(89));
        assert_eq!(parse_proc_stat_pgid("garbage"), None);
        assert_eq!(force_quit_pgid(500, 500, 100, 100), Some(500));
        assert_eq!(force_quit_pgid(1, 1, 100, 100), None, "never init");
        assert_eq!(force_quit_pgid(100, 100, 100, 100), None, "never self");
        assert_eq!(force_quit_pgid(500, 100, 100, 100), None, "never own group");
        assert_eq!(force_quit_pgid(0, -1, 100, 100), None, "no pid, no kill");
    }

    #[test]
    fn menu_target_resolves_by_identity_not_index() {
        let items = vec![
            ("files".to_string(), None),
            ("notes".to_string(), None),
            ("file".to_string(), Some("/home/alex/a.txt".to_string())),
        ];
        assert_eq!(resolve_menu_index(&items, &("notes".into(), None)), Some(1));
        // After a rebuild drops "files", notes shifts to 0;
        // identity still finds notes, never the neighbour.
        assert_eq!(resolve_menu_index(&items[1..], &("notes".into(), None)), Some(0));
        assert_eq!(resolve_menu_index(&items, &("gone".into(), None)), None);
        assert_eq!(resolve_menu_index(&items,
            &("file".into(), Some("/home/alex/b.txt".into()))), None);
    }
}
